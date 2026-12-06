// Counterpart in sigrok:
//   libsigrok/src/scpi/scpi_serial.c,
//   Copyright (C) 2013 poljar (Damir Jelic) <poljarinho@gmail.com>,
//   Copyright (C) 2013 Martin Ling <martin-sigrok@earth.li>,
//   with commits by Bert Vermeulen, Uwe Hermann, Gerhard Sittig,
//   Aurelien Jacobs, Guido Trentalancia, Frank Stettner
//   (libsigrok libsigrok-unreleased-1855-g20baa77f).
// This file is a port of the sigrok counterpart, GPL-3.0-or-later like
//   it.

//! SCPI over a serial port: responses end at a newline.
//!
//! A read that ends in a line feed, or in the line feed and carriage return some
//! meters send, ends the answer, and the carriage return goes. Not inside an IEEE
//! 488.2 definite length block (`#`, a digit, that many digits of length), whose
//! bytes are data: a block's line end is the one after its length. C's
//! `scpi_serial_read_data` looks only at a read's last bytes (`scpi_serial.c`), so a
//! read that ends on samples 0x0a 0x0d drops the 0x0d and the block comes up one
//! byte short, and one that ends on a 0x0a ends the answer early.

use crate::core::{Error, Result};
use crate::scpi::ScpiTransport;
use crate::scpi::tcp::{Shape, shape};
use crate::serial::{Params, Port};
use std::time::Duration;

/// A serial port carrying SCPI.
pub struct Serial {
    port: Option<Box<dyn Port>>,
    open: How,
    resource: String,
    got_newline: bool,
    /// What this answer is, as far as its first bytes say.
    shape: Shape,
    /// Its first bytes, until they say.
    head: Vec<u8>,
    /// The bytes of this answer read so far.
    read: usize,
}

/// How to open the port again.
enum How {
    /// With these parameters.
    Params(Params),
    /// With the line it has.
    KeepingLine,
    /// It came open, so it stays so: a close does nothing.
    Given,
}

impl Serial {
    /// Opens `path` with `params`.
    pub fn open(path: &str, params: Params) -> Result<Serial> {
        let port = crate::serial::open(path, params)?;
        let open = How::Params(params);
        Ok(Serial::new(port, open, path.to_owned()))
    }

    /// Opens `path` with the line it has: `serial_open` with no `serialcomm`.
    pub fn open_keeping_line(path: &str) -> Result<Serial> {
        let port = crate::serial::open_keeping_line(path)?;
        let open = How::KeepingLine;
        Ok(Serial::new(port, open, path.to_owned()))
    }

    /// Wraps an open port, e.g. a replay.
    pub fn from_port(port: Box<dyn Port>) -> Serial {
        let resource = port.name().to_owned();
        Serial::new(port, How::Given, resource)
    }

    fn new(port: Box<dyn Port>, open: How, resource: String) -> Serial {
        let (shape, head) = (Shape::Unsure, Vec::new());
        Serial { port: Some(port), open, resource, got_newline: false, shape, head, read: 0 }
    }

    fn port(&mut self) -> Result<&mut Box<dyn Port>> {
        self.port.as_mut().ok_or_else(|| Error::device("the serial port is closed"))
    }
}

impl ScpiTransport for Serial {
    fn resource(&self) -> &str {
        &self.resource
    }

    fn send(&mut self, data: &[u8]) -> Result<()> {
        self.port()?.write(data)
    }

    fn read_begin(&mut self) -> Result<()> {
        self.got_newline = false;
        self.shape = Shape::Unsure;
        self.head.clear();
        self.read = 0;
        Ok(())
    }

    fn read_data(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        let mut n = self.port()?.read(buf, timeout)?;
        if self.shape == Shape::Unsure {
            let want = 11usize.saturating_sub(self.head.len()).min(n);
            self.head.extend_from_slice(&buf[..want]);
            self.shape = shape(&self.head);
        }
        // Where in this read the bytes past a block's data start: only those can
        // be a line end.
        let data_end = match self.shape {
            Shape::Block(total) => total,
            Shape::Text | Shape::Unsure => 0,
        };
        let from = data_end.saturating_sub(self.read).min(n);
        self.read += n;
        let tail = &buf[from..n];
        // The usual NL, or the NL CR some meters send.
        self.got_newline = false;
        if tail.ends_with(b"\n") {
            self.got_newline = true;
        } else if tail.ends_with(b"\n\r") {
            n -= 1;
            self.got_newline = true;
        }
        Ok(n)
    }

    fn read_complete(&self) -> bool {
        self.got_newline
    }

    fn purge(&mut self) -> Result<()> {
        self.port()?.purge()
    }

    fn discard(&mut self, timeout: Duration) -> Result<Option<usize>> {
        let mut buf = [0u8; 256];
        self.port()?.read(&mut buf, timeout).map(Some)
    }

    fn close(&mut self) -> Result<()> {
        if !matches!(self.open, How::Given) {
            self.port = None;
        }
        Ok(())
    }

    /// Nothing when it is open: a second open of a tty is refused.
    fn reopen(&mut self) -> Result<()> {
        if self.port.is_some() {
            return Ok(());
        }
        match &self.open {
            How::Params(params) => {
                self.port = Some(crate::serial::open(&self.resource, *params)?);
            }
            How::KeepingLine => {
                self.port = Some(crate::serial::open_keeping_line(&self.resource)?);
            }
            How::Given => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scpi::Scpi;
    use std::collections::VecDeque;

    /// A port whose reads bring these pieces, one a read.
    struct Pieces(VecDeque<Vec<u8>>);

    impl Port for Pieces {
        fn name(&self) -> &'static str {
            "pieces"
        }
        fn set_params(&mut self, _: Params) -> Result<()> {
            Ok(())
        }
        fn set_handshake(&mut self, _: Option<bool>, _: Option<bool>) -> Result<()> {
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8], _: Duration) -> Result<usize> {
            let Some(mut piece) = self.0.pop_front() else { return Ok(0) };
            let n = piece.len().min(buf.len());
            buf[..n].copy_from_slice(&piece[..n]);
            if n < piece.len() {
                self.0.push_front(piece.split_off(n));
            }
            Ok(n)
        }
        fn write(&mut self, _: &[u8]) -> Result<()> {
            Ok(())
        }
        fn purge(&mut self) -> Result<()> {
            Ok(())
        }
    }

    fn serial(pieces: &[&[u8]]) -> Serial {
        Serial::from_port(Box::new(Pieces(pieces.iter().map(|p| p.to_vec()).collect())))
    }

    /// Reads as `rigol-ds` does: its header, then its data by its length.
    fn read(s: &mut Serial, len: usize) -> Vec<u8> {
        let mut buf = vec![0u8; len];
        let mut got = 0;
        while got < len {
            let n = s.read_data(&mut buf[got..], Duration::ZERO).unwrap();
            assert!(n > 0, "short of {len} at {got}");
            got += n;
        }
        buf
    }

    /// A block's 0x0a 0x0d at the end of a read are data, and its line end after
    /// its length is a line end (#135).
    #[test]
    fn a_block_keeps_its_nl_cr() {
        let mut s = serial(&[b"#14", b"ab\n\r", b"\n"]);
        s.read_begin().unwrap();
        assert_eq!(read(&mut s, 3), b"#14");
        assert_eq!(read(&mut s, 4), b"ab\n\r");
        assert!(!s.read_complete(), "a 0x0a in a block ends nothing");
        assert_eq!(read(&mut s, 1), b"\n");
        assert!(s.read_complete());
    }

    /// The same through `get_block`, with a 0x0a ending a read inside the block.
    #[test]
    fn get_block_reads_past_a_nl_in_its_data() {
        let s = serial(&[b"#16a\n", b"\rb\n\r", b"\n"]);
        let mut scpi = Scpi::new(Box::new(s));
        assert_eq!(scpi.get_block(None).unwrap(), b"a\n\rb\n\r");
        let s = serial(&[b"#210abc\n", b"defghi"]);
        let mut scpi = Scpi::new(Box::new(s));
        assert_eq!(scpi.get_block(None).unwrap(), b"abc\ndefghi");
    }

    /// Past a block's length, and in text, NL CR is a line end and the CR goes.
    #[test]
    fn nl_cr_ends_text_and_a_block() {
        let mut s = serial(&[b"#12ab\n\r"]);
        s.read_begin().unwrap();
        let mut buf = [0u8; 16];
        assert_eq!(s.read_data(&mut buf, Duration::ZERO).unwrap(), 6);
        assert_eq!(&buf[..6], b"#12ab\n");
        assert!(s.read_complete());
        let mut scpi = Scpi::new(Box::new(serial(&[b"1.5\n\r"])));
        assert_eq!(scpi.get_data(None).unwrap(), b"1.5\n");
        let mut s = serial(&[b"#\n\r"]);
        s.read_begin().unwrap();
        assert_eq!(s.read_data(&mut buf, Duration::ZERO).unwrap(), 2, "no block");
        assert!(s.read_complete());
    }
}
