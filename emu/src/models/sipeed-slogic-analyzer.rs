// Copyright (C) 2026 Miguel Angel Ajo Pelayo <miguelangel@ajo.es>
// SPDX-License-Identifier: GPL-3.0-or-later OR Apache-2.0

//! The Sipeed `SLogic16` U3 and `SLogic32` U3 logic analyzers (`359f:3031`,
//! `359f:3032`), as the `sipeed-slogic-analyzer` driver of the vendor's
//! libsigrok branch sees them.
//!
//! The facts below are taken from that C driver (`api.c`, `protocol.c`
//! and the `slogic/` core of `sipeed/libsigrok`, branch `slogic-dev`, at
//! `bf6b346e`, which `oxrok/libsigrok` carries) and, where it says
//! "measured", from what the vendor wrote down of real analyzers: the
//! protocol notes of its web application, taken on a 16U3
//! (`sipeed/SLogicWeb`, `docs/PROTOCOL-SLOGIC16U3.md` and
//! `src/device/NOTES.md`), the test patterns of its self test
//! (`sipeed/SLogic`, `build/bench/emulation.json`) and the register list of
//! `sipeed/slogic16u3-tools`, `docs/protocol-digest.md`. The firmware is
//! closed and no analyzer or recording was at hand here, so the model has
//! never been held against a real device. What no source pins down is
//! marked "assumed" (the model's choice) or "invented" (made-up content).
//!
//! The driver's third protocol, the `SLogic8` U2 and Combo 8 (`359f:3000`,
//! `359f:0300`), is not modelled: that analyzer has no stop command that
//! works and ends its stream when the host stops reading, at a moment no
//! source pins down.
//!
//! A `SLogic16` U3 was then at hand (firmware `202512191855` and, updated,
//! `202610230557`, on a 5 Gbit/s port of a Mac, 2026-11-30), and what it
//! showed with either is marked "seen": its
//! descriptors, the mailbox's answers after a reset, and the start of its
//! stream. The model as a whole was not held against it: the emulator has
//! no link of that speed.
//!
//! **The device**: device class `ff`, subclass `ff`, protocol `ff`,
//! `bcdDevice` 0.02, one configuration, interface 0 (the driver claims it)
//! of the same class (all seen), with the bulk endpoint the driver reads,
//! 2 IN, for the samples (`ep_in`). The unit's interface has a second
//! endpoint, which no source names and the model leaves out.
//! `model=16u3|32u3` picks the analyzer (16U3 by default). The driver
//! reads the serial number string, which is the firmware's build time
//! (the digest: `202610230648`); `serial=TEXT` sets it. The strings are
//! `Sipeed` and `SLogic16 U3` (seen; the 32U3's by analogy). The driver
//! reads neither.
//!
//! The real analyzers are USB 3 devices, 5 Gbit/s for the 16U3 and 10 for
//! the 32U3, and the emulator offers high speed only. The driver takes the
//! link from the host (`libusb_get_device_speed()`), names the device by
//! it, `(480M) SLogic16 U3`, and holds the rate to 320 MHz over the channel
//! count there: 16 channels at 20 MHz, 8 at 40, 4 at 80. So the model is
//! the analyzer on a USB 2 port, and the rates of a USB 3 link are out of
//! its reach.
//!
//! **Registers** are 32 bits, little endian, one a vendor control
//! transfer: a read is `c0 00`, a write `40 01`, `wValue` the address,
//! `wIndex` 0, 4 bytes (`REQ_REG_READ`, `REQ_REG_WRITE`).
//!
//! | address | register | |
//! |---|---|---|
//! | `0004` | control | write 0 to stop, 1 to run, 2 to reset; reads back bit 0 while a capture runs (the digest) |
//! | `0008` | flags | reads 0 (the digest: bit 1 is an overflow, written to clear; no C path reads it) |
//! | `000c` | mailbox | write a command, read its header |
//! | `0010`..`001c` | payload | the command's words |
//!
//! A mailbox command is one of 1 (channels), 2 (samplerate), 3
//! (threshold), 5 (pattern). The header read back has bit 16 set once the
//! payload can be read, the payload's length in bytes in bits 9 to 15 and
//! the command again in its low bits (measured). The length is that of
//! the register behind it, not a count of words: a 16U3 says 2, 8, 2 and
//! 1 for the four commands (measured: `00010401`, `00011002`, `00010403`,
//! `00010205`), and the driver rounds each up to whole words. A 32U3's
//! mask is taken to be 4 bytes (assumed). The driver then reads the
//! payload, writes it back changed and reads it once more:
//!
//! - channels: one word, the mask of the channels sampled, the low 4, 8,
//!   16 or 32;
//! - samplerate: two words. The low half of the first is the index of a
//!   clock base and its high half that base in MHz, 0 for an index with
//!   none; a write of the first word selects the index it names. The
//!   second word is the divider less one. The 32U3's bases are 1400 and
//!   800 MHz (the driver's comment); the 16U3 has 800 MHz at index 0
//!   (measured), and that it has no other is assumed. `bases=A,B..` sets
//!   them, up to 4;
//! - threshold: one word, the DAC's count, `volts / 6.66 * 1024` rounded,
//!   at most 923 for the driver's 6 V;
//! - pattern: one word, 0 for the inputs, 1 and 2 for the analyzer's own
//!   test patterns.
//!
//! A reset selects base index 0 (the driver's comment) and stops a
//! capture, and each command's payload then reads as it does on the unit
//! (seen): every channel in the mask, a divider of 10, a DAC count of 310
//! and pattern 0. The driver writes all four after every reset, and the
//! model takes that for the device's rule, so a run with one of them
//! unwritten since the reset is flagged.
//!
//! **A capture**: after a run the analyzer streams on endpoint 2 with no
//! framing, a sample after another, bit 0 being D0: 4 channels are two
//! samples a byte, the earlier in the low half, 8 a byte, 16 and 32 two
//! and four bytes little endian. The 16U3 starts mid word, and the driver
//! drops the first 4 bytes of each run (`first_drop_bytes`; the digest
//! says the same): the model sends 4 bytes of `ee` there (invented; the
//! unit sent 4 of `00`, and with its older firmware at times up to 8
//! samples more of the pattern as it stood before its counter began
//! anew, which the model does not).
//!
//! The samples of pattern 2, `Emulation`, are the analyzer's (measured, on
//! both, in every mode): a counter of 16 bits from 0 at each run, one step
//! a sample, with its bits 0 to 2 inverted, so a 16U3's first samples are
//! `0007`, `0006`, `0005`; a 32U3's upper 16 channels are the pairs
//! `c0 ~c0 c1 ~c1 c2 ~c2 ~c3 c3 .. ~c7 c7` of that counter's low byte.
//! Pattern 0, the inputs, and pattern 1, whose data no source gives, are
//! the plain counter (invented), so bit n toggles every 2^n samples.
//! Nothing comes from the endpoint while the analyzer is stopped.
//!
//! A real analyzer streams until it is stopped. So does the model, each
//! transfer filled to the host's length. `transfers=N` is an emulation
//! artifact for the captures whose number of transfers would otherwise
//! depend on when the host's stop lands (a trigger, no sample limit): the
//! model then sends N transfers a run and falls silent. A capture that
//! wants more than they hold meets that silence, which is the driver's
//! path for a stream that stalls.
//!
//! **Pedantic checks**: a control request that is not one of the two, has
//! another length than 4 or an index other than 0; a register the driver
//! has no path to (the vendor's notes list more: a temperature at `0048`,
//! a debug state at `004c`, a memory test at `0050`, and diagnostics at
//! `0018` to `0020`, a write to one of which stops the stream); a control
//! value other
//! than 0, 1 or 2; a mailbox command that is none of the four; a payload
//! read or written with no command begun since the reset, or past the
//! command's length; a channel mask the analyzer has no mode for; a base
//! index of 4 or more; a divider with no base selected, or giving a rate
//! the analyzer has no mode for at that channel count; a DAC count over
//! 1023; a pattern over 2; a run with a setting unwritten since the
//! reset, or while a capture runs; an OUT transfer, or an IN transfer from
//! another endpoint than 2.
//!
//! **Faults**, all off by default: `stall=stop|run|reset` STALLs that
//! write of the control register, `stall-aux=N` the write of mailbox
//! command N, `stall-read=header|payload` every read of the mailbox's
//! header or of its payload, `busy=N` holds the header's ready bit back for N reads of
//! each command (the driver gives up after 8), `swallow=N` lets the first
//! N runs since the attach start nothing (the firmware that swallows a
//! run, which the driver arms again once), `stall-in=N` STALLs the Nth
//! sample transfer of each run (a one-shot STALL is an emulation artifact:
//! a real one halts the endpoint until it is cleared), `stale=N` leaves N
//! bytes of an old capture in the endpoint after an attach, which the
//! driver's drain at the open meets.

use crate::descriptor::{self, DeviceDescriptor};
use crate::model::{Descriptors, DeviceModel, Reply, Setup, Speed, Violations};
use crate::{Error, Result};

/// The model name.
pub const NAME: &str = "sipeed-slogic-analyzer";
/// What `oxrok-emu list` says about it.
pub const ABOUT: &str = "Sipeed SLogic16 U3 and SLogic32 U3 logic analyzers on a USB 2 link (359f:3031, \
                         359f:3032, vendor registers); model=16u3|32u3, serial=TEXT, bases=MHZ,.., \
                         transfers=N; faults: stall=stop|run|reset, stall-aux=N, \
                         stall-read=header|payload, busy=N, swallow=N, stall-in=N, stale=N";

/// The vendor id of every analyzer.
pub const VENDOR_ID: u16 = 0x359f;
/// The sample endpoint, without its direction.
pub const EP_SAMPLES: u8 = 2;
/// A serial number, the build time of the firmware the digest names.
pub const SERIAL: &str = "202610230648";
/// Data over this is logged as its digest: the sample transfers.
pub const DIGEST_ABOVE: usize = 1024;
/// The bulk packet size at high speed.
const PACKET: u16 = 512;

const REQ_READ: u8 = 0x00;
const REQ_WRITE: u8 = 0x01;
const R_CTRL: u16 = 0x0004;
const R_FLAG: u16 = 0x0008;
const R_AUX: u16 = 0x000c;
const R_PAYLOAD: u16 = 0x0010;
const CTRL_STOP: u32 = 0;
const CTRL_RUN: u32 = 1;
const CTRL_RST: u32 = 2;
const AUX_CHANNEL: u32 = 1;
const AUX_RATE: u32 = 2;
const AUX_VREF: u32 = 3;
const AUX_TEST: u32 = 5;
/// Clock base indexes the mailbox has.
const SLOTS: usize = 4;
/// The divider a reset leaves, as a 16U3 reads it back.
const RESET_DIVIDER: u32 = 10;
/// The DAC count a reset leaves.
const RESET_DAC: u32 = 0x136;
/// The byte the 16U3's partial first word is filled with.
const HEAD_BYTE: u8 = 0xee;

/// One analyzer of the family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    /// The option's value.
    pub option: &'static str,
    /// The product id.
    pub product_id: u16,
    /// The product string.
    pub product: &'static str,
    /// The payload length in bytes of the commands 1, 2, 3 and 5, as the
    /// mailbox's header says it.
    pub lengths: [usize; 4],
    /// Channel count and the highest rate in MHz of each mode.
    pub modes: &'static [(u32, u64)],
    /// Rates in MHz, as the driver lists them.
    pub rates: &'static [u64],
    /// The clock bases in MHz, by index.
    pub bases: &'static [u16],
    /// Bytes of a partial word at the start of each run.
    pub head: usize,
}

/// The `SLogic16` U3 (`slogic16u3.c`).
pub const SLOGIC16U3: Kind = Kind {
    option: "16u3",
    product_id: 0x3031,
    product: "SLogic16 U3",
    lengths: [2, 8, 2, 1],
    modes: &[(4, 800), (8, 400), (16, 200)],
    rates: &[5, 8, 10, 16, 20, 25, 32, 40, 50, 80, 100, 160, 200, 400, 800],
    bases: &[800],
    head: 4,
};
/// The `SLogic32` U3 (`slogic32u3.c`).
pub const SLOGIC32U3: Kind = Kind {
    option: "32u3",
    product_id: 0x3032,
    product: "SLogic32 U3",
    lengths: [4, 8, 2, 1],
    modes: &[(4, 1400), (8, 800), (16, 400), (32, 200)],
    rates: &[5, 8, 10, 16, 20, 25, 32, 40, 50, 80, 100, 160, 200, 400, 800, 1400],
    bases: &[1400, 800],
    head: 0,
};

/// Sample `c` of a run: the plain counter, or with `pattern` 2 the
/// analyzer's `Emulation` pattern. Bits past the mode's channels are for
/// the caller to drop.
pub fn sample(pattern: u32, c: u64) -> u32 {
    if pattern != 2 {
        return c as u32;
    }
    let c = (c & 0xffff) as u32;
    // The upper 16 channels of a 32U3: each bit of the low byte and its
    // inverse, the inverse first from bit 3 on.
    let pairs = (0..8).fold(0, |v, k| {
        let bit = c >> k & 1;
        let (even, odd) = if k < 3 { (bit, bit ^ 1) } else { (bit ^ 1, bit) };
        v | even << (2 * k) | odd << (2 * k + 1)
    });
    pairs << 16 | (c ^ 7)
}

/// `len` bytes of a run's stream from byte `offset`: `head` bytes of
/// [`HEAD_BYTE`], then the samples of `pattern` from the first on,
/// `channels` bits each.
pub fn stream_bytes(pattern: u32, channels: u32, head: usize, offset: u64, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let end = offset + len as u64;
    let mut o = offset;
    while o < end && o < head as u64 {
        out.push(HEAD_BYTE);
        o += 1;
    }
    // From here `b` counts the bytes of samples.
    let mut b = o - (head as u64).min(o);
    let last = end - (head as u64).min(end);
    let byte = |b: u64, unit: u64| (sample(pattern, b / unit) >> (8 * (b % unit))) as u8;
    match channels {
        // Two samples a byte, the earlier in the low half.
        4 => out.extend((b..last).map(|b| {
            (sample(pattern, 2 * b) & 0xf) as u8 | ((sample(pattern, 2 * b + 1) & 0xf) as u8) << 4
        })),
        n => {
            let unit = u64::from(n / 8);
            // The rest of a sample the offset cut, whole samples, then the
            // start of one the length cuts.
            while b < last && !b.is_multiple_of(unit) {
                out.push(byte(b, unit));
                b += 1;
            }
            while b + unit <= last {
                out.extend_from_slice(&sample(pattern, b / unit).to_le_bytes()[..unit as usize]);
                b += unit;
            }
            while b < last {
                out.push(byte(b, unit));
                b += 1;
            }
        }
    }
    out
}

/// A capture in progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stream {
    pattern: u32,
    channels: u32,
    /// Bytes sent.
    offset: u64,
    /// Transfers offered, one answered with a STALL too.
    sent: u32,
}

/// The emulated analyzer.
pub struct Slogic {
    kind: Kind,
    descriptors: Descriptors,
    bases: Vec<u16>,
    transfers: Option<u32>,
    stall_ctrl: Vec<u32>,
    stall_aux: Vec<u32>,
    /// Reads of the mailbox's header, and of its payload, get a STALL.
    stall_read: [bool; 2],
    busy: u32,
    swallow: u32,
    stall_in: Option<u32>,
    stale: usize,
    /// Runs still to swallow, of this attach.
    swallow_left: u32,
    /// Bytes of an old capture still in the endpoint.
    stale_left: usize,
    /// The mailbox command begun, and the header reads it still holds
    /// its ready bit back for.
    aux: Option<(u32, u32)>,
    payload: [u32; 4],
    /// What was written since the reset.
    mask: Option<u32>,
    base_index: u16,
    divider: Option<u32>,
    dac: Option<u32>,
    pattern: Option<u32>,
    stream: Option<Stream>,
}

/// The sample transfers are logged as digests.
pub fn log_rules(_options: &[(String, String)]) -> crate::txlog::Rules {
    crate::txlog::Rules { digest_above: Some(DIGEST_ABOVE), undefined: None }
}

/// An analyzer from the `-o` options; see the module documentation.
///
/// # Errors
///
/// On an unknown option or a value out of range.
pub fn build(options: &[(String, String)]) -> Result<Box<dyn DeviceModel>> {
    let mut kind = SLOGIC16U3;
    let mut serial = SERIAL.to_owned();
    let mut bases = None;
    let mut dev = Slogic::new(kind, &serial);
    for (k, v) in options {
        let number = |min: u32, max: u32| -> Result<u32> {
            v.parse()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| Error::Invalid(format!("{k}={v}: {min} to {max}")))
        };
        match k.as_str() {
            "model" => {
                kind = *[SLOGIC16U3, SLOGIC32U3]
                    .iter()
                    .find(|m| m.option == v)
                    .ok_or_else(|| Error::Invalid(format!("model={v}: 16u3 or 32u3")))?;
            }
            "serial" => {
                if v.is_empty() || v.len() > 60 || !v.is_ascii() {
                    return Err(Error::Invalid(format!("serial={v}: ASCII, 1 to 60 bytes")));
                }
                v.clone_into(&mut serial);
            }
            "bases" => {
                let list: Option<Vec<u16>> = v.split(',').map(|b| b.parse().ok()).collect();
                bases = Some(
                    list.filter(|l| (1..=SLOTS).contains(&l.len()))
                        .ok_or_else(|| Error::Invalid(format!("bases={v}: 1 to 4 bases in MHz")))?,
                );
            }
            "transfers" => dev.transfers = Some(number(0, 1_000_000)?),
            "stall" => dev.stall_ctrl.push(match v.as_str() {
                "stop" => CTRL_STOP,
                "run" => CTRL_RUN,
                "reset" => CTRL_RST,
                _ => return Err(Error::Invalid(format!("stall={v}: stop, run or reset"))),
            }),
            "stall-aux" => dev.stall_aux.push(number(1, 5)?),
            "stall-read" => match v.as_str() {
                "header" => dev.stall_read[0] = true,
                "payload" => dev.stall_read[1] = true,
                _ => return Err(Error::Invalid(format!("stall-read={v}: header or payload"))),
            },
            "busy" => dev.busy = number(0, 1000)?,
            "swallow" => dev.swallow = number(0, 1000)?,
            "stall-in" => dev.stall_in = Some(number(1, 1_000_000)?),
            "stale" => dev.stale = number(0, 16 << 20)? as usize,
            other => return Err(Error::Invalid(format!("{NAME} has no option {other}"))),
        }
    }
    dev.kind = kind;
    dev.descriptors = descriptors(kind, &serial);
    dev.bases = bases.unwrap_or_else(|| kind.bases.to_vec());
    dev.reset();
    Ok(Box::new(dev))
}

fn descriptors(kind: Kind, serial: &str) -> Descriptors {
    let mut body = Vec::new();
    body.extend_from_slice(&descriptor::interface(0, 0, 1, [0xff, 0xff, 0xff], 0));
    body.extend_from_slice(&descriptor::endpoint(0x80 | EP_SAMPLES, 2, PACKET, 0));
    let device = DeviceDescriptor {
        // A USB 3 device on a USB 2 port (assumed).
        usb: 0x0210,
        class: [0xff, 0xff, 0xff],
        max_packet0: 64,
        vendor: VENDOR_ID,
        product: kind.product_id,
        device: 0x0002,
        strings: [1, 2, 3],
        configurations: 1,
    };
    Descriptors {
        speed: Speed::High,
        device: device.bytes(),
        configs: vec![descriptor::configuration(1, 0, 0x80, 250, &body)],
        strings: vec!["Sipeed".into(), kind.product.into(), serial.to_owned()],
    }
}

impl Default for Slogic {
    fn default() -> Self {
        Self::new(SLOGIC16U3, SERIAL)
    }
}

impl Slogic {
    /// An analyzer of this kind and serial number, with no fault.
    pub fn new(kind: Kind, serial: &str) -> Slogic {
        Slogic {
            kind,
            descriptors: descriptors(kind, serial),
            bases: kind.bases.to_vec(),
            transfers: None,
            stall_ctrl: Vec::new(),
            stall_aux: Vec::new(),
            stall_read: [false; 2],
            busy: 0,
            swallow: 0,
            stall_in: None,
            stale: 0,
            swallow_left: 0,
            stale_left: 0,
            aux: None,
            payload: [0; 4],
            mask: None,
            base_index: 0,
            divider: None,
            dac: None,
            pattern: None,
            stream: None,
        }
    }

    /// Whether a capture runs.
    pub fn streaming(&self) -> bool {
        self.stream.is_some()
    }

    /// The channel mask last written.
    pub fn mask(&self) -> Option<u32> {
        self.mask
    }

    /// The samplerate last written, in Hz.
    pub fn samplerate(&self) -> Option<u64> {
        let base = u64::from(self.base(self.base_index)) * 1_000_000;
        self.divider.filter(|_| base > 0).map(|d| base / (u64::from(d) + 1))
    }

    /// The DAC count last written.
    pub fn dac(&self) -> Option<u32> {
        self.dac
    }

    /// The pattern mode last written.
    pub fn pattern(&self) -> Option<u32> {
        self.pattern
    }

    /// The base of an index in MHz, 0 for one with none.
    fn base(&self, index: u16) -> u16 {
        self.bases.get(usize::from(index)).copied().unwrap_or(0)
    }

    /// Payload bytes of a command.
    fn payload_len(&self, command: u32) -> usize {
        match command {
            AUX_CHANNEL => self.kind.lengths[0],
            AUX_RATE => self.kind.lengths[1],
            AUX_VREF => self.kind.lengths[2],
            AUX_TEST => self.kind.lengths[3],
            _ => 4,
        }
    }

    fn rate_word(&self) -> u32 {
        u32::from(self.base_index) | u32::from(self.base(self.base_index)) << 16
    }

    /// A reset: stopped, base index 0, nothing set.
    fn device_reset(&mut self) {
        self.aux = None;
        self.payload = [0; 4];
        self.mask = None;
        self.base_index = 0;
        self.divider = None;
        self.dac = None;
        self.pattern = None;
        self.stream = None;
    }

    fn run(&mut self, v: &mut Violations) {
        if self.streaming() {
            v.report("a run while a capture runs");
        }
        let unset: Vec<&str> = [
            ("the channels", self.mask.is_none()),
            ("the samplerate", self.divider.is_none()),
            ("the threshold", self.dac.is_none()),
            ("the pattern", self.pattern.is_none()),
        ]
        .iter()
        .filter(|(_, unset)| *unset)
        .map(|(what, _)| *what)
        .collect();
        if !unset.is_empty() {
            v.report(format!("a run with {} unwritten since the reset", unset.join(", ")));
        }
        if self.swallow_left > 0 {
            self.swallow_left -= 1;
            return;
        }
        let channels = self.mask.map_or(self.kind.modes[0].0, u32::count_ones);
        let pattern = self.pattern.unwrap_or(0);
        self.stream = Some(Stream { pattern, channels, offset: 0, sent: 0 });
    }

    fn write_ctrl(&mut self, value: u32, v: &mut Violations) {
        match value {
            CTRL_STOP => self.stream = None,
            CTRL_RUN => self.run(v),
            CTRL_RST => self.device_reset(),
            other => v.report(format!("control value {other:#x}, not 0, 1 or 2")),
        }
    }

    fn begin(&mut self, command: u32, v: &mut Violations) {
        self.payload = [0; 4];
        match command {
            AUX_CHANNEL => {
                let all = self.kind.modes.last().map_or(32, |(n, _)| *n);
                self.payload[0] = self.mask.unwrap_or(u32::MAX >> (32 - all));
            }
            AUX_RATE => {
                self.payload[0] = self.rate_word();
                self.payload[1] = self.divider.unwrap_or(RESET_DIVIDER);
            }
            AUX_VREF => self.payload[0] = self.dac.unwrap_or(RESET_DAC),
            AUX_TEST => self.payload[0] = self.pattern.unwrap_or(0),
            other => v.report(format!("mailbox command {other:#x} is none of 1, 2, 3 and 5")),
        }
        self.aux = Some((command, self.busy));
    }

    fn header(&mut self) -> u32 {
        let Some((command, held)) = self.aux else { return 0 };
        if held > 0 {
            self.aux = Some((command, held - 1));
            return command & 0x1ff;
        }
        1 << 16 | (self.payload_len(command) as u32) << 9 | (command & 0x1ff)
    }

    /// The payload word of a register address, when a command has one
    /// there.
    fn word(&self, address: u16, what: &str, v: &mut Violations) -> Option<usize> {
        let word = usize::from(address - R_PAYLOAD) / 4;
        let Some((command, _)) = self.aux else {
            v.report(format!("payload {what} at {address:#06x} with no mailbox command begun"));
            return None;
        };
        if word * 4 >= self.payload_len(command) {
            v.report(format!(
                "payload {what} at {address:#06x}, past the {} bytes of command {command}",
                self.payload_len(command)
            ));
            return None;
        }
        Some(word)
    }

    fn write_payload(&mut self, word: usize, value: u32, v: &mut Violations) {
        let Some((command, _)) = self.aux else { return };
        self.payload[word] = value;
        match (command, word) {
            (AUX_CHANNEL, _) => {
                if !self.kind.modes.iter().any(|(n, _)| value == u32::MAX >> (32 - n)) {
                    v.report(format!("channel mask {value:#010x}, which is no mode of the analyzer"));
                }
                self.mask = Some(value);
            }
            (AUX_RATE, 0) => {
                let index = value as u16;
                if usize::from(index) >= SLOTS {
                    v.report(format!("clock base index {index}, the mailbox has {SLOTS}"));
                }
                self.base_index = index;
                self.payload[0] = self.rate_word();
            }
            (AUX_RATE, _) => {
                let base = u64::from(self.base(self.base_index));
                let channels = self.mask.map_or(0, u32::count_ones);
                let limit = self.kind.modes.iter().find(|(n, _)| *n == channels).map(|(_, r)| *r);
                let divider = u64::from(value) + 1;
                if base == 0 {
                    v.report(format!(
                        "a divider with clock base index {} selected, which has none",
                        self.base_index
                    ));
                } else if base % divider != 0 || !self.kind.rates.contains(&(base / divider)) {
                    v.report(format!("divider {divider} of {base} MHz, which is no rate of the analyzer"));
                } else if limit.is_some_and(|l| base / divider > l) {
                    v.report(format!(
                        "{} MHz with {channels} channels, over that mode's {} MHz",
                        base / divider,
                        limit.unwrap_or(0)
                    ));
                }
                self.divider = Some(value);
            }
            (AUX_VREF, _) => {
                if value > 1023 {
                    v.report(format!("DAC count {value}, over 1023"));
                }
                self.dac = Some(value);
            }
            (AUX_TEST, _) => {
                if value > 2 {
                    v.report(format!("pattern {value}, not 0, 1 or 2"));
                }
                self.pattern = Some(value);
            }
            _ => {}
        }
    }
}

impl DeviceModel for Slogic {
    fn name(&self) -> &'static str {
        NAME
    }

    fn descriptors(&self) -> &Descriptors {
        &self.descriptors
    }

    fn control(&mut self, setup: Setup, data: &[u8], v: &mut Violations) -> Reply {
        let read = match (setup.request_type, setup.request) {
            (0xc0, REQ_READ) => true,
            (0x40, REQ_WRITE) => false,
            _ => {
                v.report(format!(
                    "request {:#04x} {:#04x} value {:#06x}: not a register read (c0 00) or write \
                     (40 01)",
                    setup.request_type, setup.request, setup.value
                ));
                return Reply::Stall;
            }
        };
        if setup.index != 0 {
            v.report(format!("register request with index {:#06x}, not 0", setup.index));
        }
        let length = if read { usize::from(setup.length) } else { data.len() };
        if length != 4 {
            v.report(format!("a register transfer of {length} bytes, a register is 4"));
            return Reply::Stall;
        }
        let address = setup.value;
        if read {
            let payload = (R_PAYLOAD..R_PAYLOAD + 16).contains(&address);
            if address == R_AUX && self.stall_read[0] || payload && self.stall_read[1] {
                return Reply::Stall;
            }
            let value = match address {
                R_CTRL => u32::from(self.streaming()),
                R_FLAG => 0,
                R_AUX => self.header(),
                a if (R_PAYLOAD..R_PAYLOAD + 16).contains(&a) && a % 4 == 0 => {
                    self.word(a, "read", v).map_or(0, |w| self.payload[w])
                }
                other => {
                    v.report(format!("a read of register {other:#06x}, which the driver has no path to"));
                    0
                }
            };
            return Reply::Data(value.to_le_bytes().to_vec());
        }
        let value = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        match address {
            R_CTRL => {
                if self.stall_ctrl.contains(&value) {
                    return Reply::Stall;
                }
                self.write_ctrl(value, v);
            }
            R_AUX => {
                if self.stall_aux.contains(&value) {
                    return Reply::Stall;
                }
                self.begin(value, v);
            }
            a if (R_PAYLOAD..R_PAYLOAD + 16).contains(&a) && a % 4 == 0 => {
                if let Some(w) = self.word(a, "write", v) {
                    self.write_payload(w, value, v);
                }
            }
            other => {
                v.report(format!("a write of register {other:#06x}, which the driver has no path to"));
            }
        }
        Reply::ack()
    }

    fn out(&mut self, ep: u8, _data: &[u8], v: &mut Violations) -> Reply {
        v.report(format!("OUT transfer to endpoint {ep}: the analyzer has no OUT endpoint"));
        Reply::Stall
    }

    fn in_transfer(&mut self, ep: u8, max: usize, v: &mut Violations) -> Reply {
        if ep != EP_SAMPLES {
            v.report(format!("IN transfer from endpoint {ep}, the samples are on {EP_SAMPLES}"));
            return Reply::Stall;
        }
        let Some(mut s) = self.stream else {
            // What an old capture left, for whoever reads while stopped.
            if self.stale_left == 0 {
                return Reply::Nak;
            }
            let n = self.stale_left.min(max);
            self.stale_left -= n;
            return Reply::Data(vec![HEAD_BYTE; n]);
        };
        if self.transfers.is_some_and(|t| s.sent >= t) {
            return Reply::Nak;
        }
        s.sent += 1;
        if self.stall_in == Some(s.sent) {
            self.stream = Some(s);
            return Reply::Stall;
        }
        let data = stream_bytes(s.pattern, s.channels, self.kind.head, s.offset, max);
        s.offset += max as u64;
        self.stream = Some(s);
        Reply::Data(data)
    }

    fn reset(&mut self) {
        // A new attach is an analyzer plugged in again.
        self.device_reset();
        self.swallow_left = self.swallow;
        self.stale_left = self.stale;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    fn write(dev: &mut dyn DeviceModel, address: u16, value: u32, v: &mut Violations) -> Reply {
        let setup =
            Setup { request_type: 0x40, request: REQ_WRITE, value: address, index: 0, length: 4 };
        dev.control(setup, &value.to_le_bytes(), v)
    }

    fn read(dev: &mut dyn DeviceModel, address: u16, v: &mut Violations) -> u32 {
        let setup =
            Setup { request_type: 0xc0, request: REQ_READ, value: address, index: 0, length: 4 };
        match dev.control(setup, &[], v) {
            Reply::Data(d) => u32::from_le_bytes([d[0], d[1], d[2], d[3]]),
            other => panic!("no register value: {other:?}"),
        }
    }

    /// One mailbox command as the driver runs it: begun, the header and
    /// the payload read, `words` written back and read again.
    fn aux(dev: &mut dyn DeviceModel, command: u32, words: &[u32], v: &mut Violations) -> Vec<u32> {
        write(dev, R_AUX, command, v);
        let header = read(dev, R_AUX, v);
        assert_eq!(header >> 16 & 1, 1, "ready");
        assert_eq!(header & 0x1ff, command, "the command comes back");
        // The length is the register's; the driver rounds it up to words.
        assert_eq!(((header & 0xffff) >> 9).div_ceil(4), words.len() as u32, "payload length");
        for (i, w) in words.iter().enumerate() {
            read(dev, R_PAYLOAD + 4 * i as u16, v);
            write(dev, R_PAYLOAD + 4 * i as u16, *w, v);
        }
        (0..words.len()).map(|i| read(dev, R_PAYLOAD + 4 * i as u16, v)).collect()
    }

    /// The driver's configure: 16 channels at 20 MHz, 1.7 V, the inputs.
    fn configure(dev: &mut dyn DeviceModel, v: &mut Violations) {
        write(dev, R_CTRL, CTRL_RST, v);
        write(dev, R_CTRL, CTRL_STOP, v);
        aux(dev, AUX_CHANNEL, &[0xffff], v);
        aux(dev, AUX_RATE, &[0, 39], v);
        aux(dev, AUX_VREF, &[261], v);
        aux(dev, AUX_TEST, &[0], v);
    }

    fn data(r: Reply) -> Vec<u8> {
        match r {
            Reply::Data(d) => d,
            other => panic!("no data: {other:?}"),
        }
    }

    #[test]
    fn descriptors_are_the_drivers() {
        let dev = Slogic::default();
        let d = dev.descriptors();
        assert_eq!((d.vendor_id(), d.product_id()), (0x359f, 0x3031));
        assert_eq!((d.device[4], d.strings[1].as_str()), (0xff, "SLogic16 U3"));
        assert_eq!(d.strings[2], SERIAL);
        let dev = build(&opts(&[("model", "32u3"), ("serial", "x1")])).unwrap();
        assert_eq!(dev.descriptors().product_id(), 0x3032);
        assert_eq!(dev.descriptors().strings[2], "x1");
        for bad in [
            ("model", "8u2"),
            ("serial", ""),
            ("bases", "1,2,3,4,5"),
            ("bases", "x"),
            ("stall", "go"),
            ("stall-aux", "0"),
            ("stall-read", "all"),
            ("stall-in", "0"),
        ] {
            assert!(build(&opts(&[bad])).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_capture_as_the_driver_runs_it() {
        let mut dev = Slogic::default();
        let mut v = Violations::default();
        // Nothing while stopped, as the drain at the open finds.
        assert_eq!(dev.in_transfer(EP_SAMPLES, 512, &mut v), Reply::Nak);
        configure(&mut dev, &mut v);
        assert_eq!((dev.mask(), dev.samplerate()), (Some(0xffff), Some(20_000_000)));
        assert_eq!((dev.dac(), dev.pattern()), (Some(261), Some(0)));
        assert_eq!(dev.in_transfer(EP_SAMPLES, 512, &mut v), Reply::Nak);
        write(&mut dev, R_CTRL, CTRL_RUN, &mut v);
        assert_eq!(read(&mut dev, R_CTRL, &mut v), 1);
        // The partial word, then the counter, two bytes a sample.
        assert_eq!(data(dev.in_transfer(EP_SAMPLES, 10, &mut v)), [
            0xee, 0xee, 0xee, 0xee, 0, 0, 1, 0, 2, 0
        ]);
        assert_eq!(data(dev.in_transfer(EP_SAMPLES, 4, &mut v)), [3, 0, 4, 0]);
        write(&mut dev, R_CTRL, CTRL_STOP, &mut v);
        assert!(!dev.streaming());
        assert_eq!(dev.in_transfer(EP_SAMPLES, 4, &mut v), Reply::Nak);
        // The next run counts from 0 again, without a reset in between.
        write(&mut dev, R_CTRL, CTRL_RUN, &mut v);
        assert_eq!(data(dev.in_transfer(EP_SAMPLES, 6, &mut v))[4..], [0, 0]);
        assert_eq!(v.drain(), Vec::<String>::new());
    }

    #[test]
    fn the_stream_of_each_mode() {
        assert_eq!(stream_bytes(0, 4, 0, 0, 3), [0x10, 0x32, 0x54]);
        assert_eq!(stream_bytes(0, 4, 0, 7, 2), [0xfe, 0x10]);
        assert_eq!(stream_bytes(0, 8, 0, 254, 3), [254, 255, 0]);
        assert_eq!(stream_bytes(0, 16, 4, 3, 5), [0xee, 0, 0, 1, 0]);
        assert_eq!(stream_bytes(1, 16, 0, 2 * 0x1ff, 4), [0xff, 1, 0, 2]);
        assert_eq!(stream_bytes(0, 32, 0, 4 * 0x1_0203, 8), [3, 2, 1, 0, 4, 2, 1, 0]);
        // The Emulation pattern, as the vendor's notes print its first
        // bytes for a 16U3: `0700 0600 0500`, `07 06 05 04`, `67 45 23 01`.
        assert_eq!(stream_bytes(2, 16, 0, 0, 6), [7, 0, 6, 0, 5, 0]);
        assert_eq!(stream_bytes(2, 8, 0, 0, 4), [7, 6, 5, 4]);
        assert_eq!(stream_bytes(2, 4, 0, 0, 4), [0x67, 0x45, 0x23, 0x01]);
        // From bit 3 on the counter is itself, and it is 16 bits long.
        assert_eq!(stream_bytes(2, 16, 4, 4 + 2 * 8, 4), [0x0f, 0, 0x0e, 0]);
        assert_eq!(stream_bytes(2, 16, 0, 2 * 0xffff, 4), [0xf8, 0xff, 7, 0]);
        // A 32U3's upper channels: c0 ~c0 c1 ~c1 c2 ~c2, then ~c3 c3 on.
        assert_eq!(sample(2, 0), 0x556a_0007);
        assert_eq!(sample(2, 0xff) >> 16, 0xaa95);
        assert_eq!(stream_bytes(2, 32, 0, 0, 4), sample(2, 0).to_le_bytes());
        // A 32U3 has no partial word.
        let mut dev = build(&opts(&[("model", "32u3")])).unwrap();
        let mut v = Violations::default();
        write(dev.as_mut(), R_CTRL, CTRL_RST, &mut v);
        aux(dev.as_mut(), AUX_CHANNEL, &[0xffff_ffff], &mut v);
        // 10 MHz of the second base: the first is 1400, which 10 divides too.
        assert_eq!(aux(dev.as_mut(), AUX_RATE, &[1, 79], &mut v), [800 << 16 | 1, 79]);
        aux(dev.as_mut(), AUX_VREF, &[0], &mut v);
        aux(dev.as_mut(), AUX_TEST, &[2], &mut v);
        write(dev.as_mut(), R_CTRL, CTRL_RUN, &mut v);
        // The pattern was set to Emulation: its first two samples.
        assert_eq!(data(dev.in_transfer(EP_SAMPLES, 8, &mut v)), [7, 0, 0x6a, 0x55, 6, 0, 0x69, 0x55]);
        assert_eq!(v.drain(), Vec::<String>::new());
    }

    #[test]
    fn the_clock_bases_by_index() {
        let mut dev = build(&opts(&[("model", "32u3")])).unwrap();
        let mut v = Violations::default();
        write(dev.as_mut(), R_AUX, AUX_RATE, &mut v);
        assert_eq!(read(dev.as_mut(), R_AUX, &mut v), 0x0001_1002);
        assert_eq!(read(dev.as_mut(), R_PAYLOAD, &mut v), 1400 << 16);
        // The driver's walk: the next index, then one with no base.
        write(dev.as_mut(), R_PAYLOAD, 1400 << 16 | 1, &mut v);
        assert_eq!(read(dev.as_mut(), R_PAYLOAD, &mut v), 800 << 16 | 1);
        write(dev.as_mut(), R_PAYLOAD, 800 << 16 | 2, &mut v);
        assert_eq!(read(dev.as_mut(), R_PAYLOAD, &mut v), 2);
        // A reset selects index 0 again.
        write(dev.as_mut(), R_CTRL, CTRL_RST, &mut v);
        write(dev.as_mut(), R_AUX, AUX_RATE, &mut v);
        assert_eq!(read(dev.as_mut(), R_PAYLOAD, &mut v), 1400 << 16);
        assert_eq!(v.drain(), Vec::<String>::new());
        let mut dev = build(&opts(&[("bases", "1400,800")])).unwrap();
        write(dev.as_mut(), R_AUX, AUX_RATE, &mut v);
        assert_eq!(read(dev.as_mut(), R_PAYLOAD, &mut v), 1400 << 16);
    }

    /// Runs `f` on a configured analyzer; it must be flagged with `what`.
    fn flagged(what: &str, f: impl FnOnce(&mut Slogic, &mut Violations)) {
        let mut dev = Slogic::default();
        let mut v = Violations::default();
        configure(&mut dev, &mut v);
        assert!(v.is_empty());
        f(&mut dev, &mut v);
        let got = v.drain();
        assert!(got.iter().any(|m| m.contains(what)), "{what}: {got:?}");
    }

    /// One violation of each kind.
    #[test]
    fn what_the_analyzer_would_not_take_is_flagged() {
        let request = |request_type, request, index, length| Setup {
            request_type,
            request,
            value: R_CTRL,
            index,
            length,
        };
        flagged("not a register read", |d, v| {
            assert_eq!(d.control(request(0xc0, 0x31, 0, 4), &[], v), Reply::Stall);
        });
        flagged("not a register read", |d, v| {
            d.control(request(0x40, REQ_READ, 0, 4), &[0; 4], v);
        });
        flagged("index 0x0001", |d, v| {
            d.control(request(0xc0, REQ_READ, 1, 4), &[], v);
        });
        flagged("transfer of 2 bytes", |d, v| {
            assert_eq!(d.control(request(0xc0, REQ_READ, 0, 2), &[], v), Reply::Stall);
        });
        flagged("transfer of 8 bytes", |d, v| {
            d.control(request(0x40, REQ_WRITE, 0, 8), &[0; 8], v);
        });
        flagged("a read of register 0x0048", |d, v| {
            read(d, 0x0048, v);
        });
        flagged("a write of register 0x0020", |d, v| {
            write(d, 0x0020, 0, v);
        });
        flagged("a read of register 0x0012", |d, v| {
            read(d, 0x0012, v);
        });
        flagged("control value 0x3", |d, v| {
            write(d, R_CTRL, 3, v);
        });
        flagged("mailbox command 0x4", |d, v| {
            write(d, R_AUX, 4, v);
        });
        flagged("past the 2 bytes of command 1", |d, v| {
            write(d, R_AUX, AUX_CHANNEL, v);
            read(d, R_PAYLOAD + 4, v);
        });
        flagged("past the 8 bytes of command 2", |d, v| {
            write(d, R_AUX, AUX_RATE, v);
            write(d, R_PAYLOAD + 8, 0, v);
        });
        flagged("channel mask 0x00000fff", |d, v| {
            aux(d, AUX_CHANNEL, &[0xfff], v);
        });
        flagged("channel mask 0xffffffff", |d, v| {
            aux(d, AUX_CHANNEL, &[u32::MAX], v);
        });
        flagged("clock base index 4", |d, v| {
            write(d, R_AUX, AUX_RATE, v);
            write(d, R_PAYLOAD, 4, v);
        });
        flagged("which has none", |d, v| {
            aux(d, AUX_RATE, &[1, 39], v);
        });
        flagged("divider 3 of 800 MHz", |d, v| {
            aux(d, AUX_RATE, &[0, 2], v);
        });
        flagged("divider 800 of 800 MHz", |d, v| {
            aux(d, AUX_RATE, &[0, 799], v);
        });
        flagged("400 MHz with 16 channels, over that mode's 200 MHz", |d, v| {
            aux(d, AUX_RATE, &[0, 1], v);
        });
        flagged("DAC count 1024", |d, v| {
            aux(d, AUX_VREF, &[1024], v);
        });
        flagged("pattern 3", |d, v| {
            aux(d, AUX_TEST, &[3], v);
        });
        flagged("while a capture runs", |d, v| {
            write(d, R_CTRL, CTRL_RUN, v);
            assert!(v.is_empty());
            write(d, R_CTRL, CTRL_RUN, v);
        });
        flagged("the samplerate, the pattern unwritten since the reset", |d, v| {
            write(d, R_CTRL, CTRL_RST, v);
            aux(d, AUX_CHANNEL, &[0xff], v);
            aux(d, AUX_VREF, &[0], v);
            write(d, R_CTRL, CTRL_RUN, v);
        });
        flagged("no OUT endpoint", |d, v| {
            assert_eq!(d.out(2, &[0; 4], v), Reply::Stall);
        });
        flagged("IN transfer from endpoint 1", |d, v| {
            assert_eq!(d.in_transfer(1, 512, v), Reply::Stall);
        });
        // With no command begun since the reset.
        let mut dev = Slogic::default();
        let mut v = Violations::default();
        read(&mut dev, R_PAYLOAD, &mut v);
        assert!(v.drain()[0].contains("with no mailbox command begun"));
        assert_eq!(read(&mut dev, R_AUX, &mut v), 0);
        write(&mut dev, R_PAYLOAD, 1, &mut v);
        assert!(v.drain()[0].contains("payload write at 0x0010 with no mailbox command"));
    }

    #[test]
    fn what_the_digest_documents_is_not_flagged() {
        let mut dev = Slogic::default();
        let mut v = Violations::default();
        assert_eq!(read(&mut dev, R_CTRL, &mut v), 0);
        assert_eq!(read(&mut dev, R_FLAG, &mut v), 0);
        // 6 V, the highest threshold the driver sends.
        configure(&mut dev, &mut v);
        aux(&mut dev, AUX_VREF, &[923], &mut v);
        // Four channels at their 80 MHz of a USB 2 link, and at 800.
        aux(&mut dev, AUX_CHANNEL, &[0xf], &mut v);
        aux(&mut dev, AUX_RATE, &[0, 9], &mut v);
        assert_eq!(dev.samplerate(), Some(80_000_000));
        aux(&mut dev, AUX_RATE, &[0, 0], &mut v);
        assert_eq!(v.drain(), Vec::<String>::new());
    }

    #[test]
    fn faults() {
        let mut v = Violations::default();
        for (option, value) in [("stop", CTRL_STOP), ("run", CTRL_RUN), ("reset", CTRL_RST)] {
            let mut dev = build(&opts(&[("stall", option)])).unwrap();
            for other in [CTRL_STOP, CTRL_RUN, CTRL_RST] {
                configure(dev.as_mut(), &mut v);
                v.drain();
                let r = write(dev.as_mut(), R_CTRL, other, &mut v);
                assert_eq!(r == Reply::Stall, other == value, "{option} {other}");
            }
        }
        let mut dev = build(&opts(&[("stall-aux", "3")])).unwrap();
        assert_eq!(write(dev.as_mut(), R_AUX, AUX_RATE, &mut v), Reply::ack());
        assert_eq!(write(dev.as_mut(), R_AUX, AUX_VREF, &mut v), Reply::Stall);
        let read_of = |dev: &mut dyn DeviceModel, address, v: &mut Violations| {
            let setup =
                Setup { request_type: 0xc0, request: REQ_READ, value: address, index: 0, length: 4 };
            dev.control(setup, &[], v)
        };
        let mut dev = build(&opts(&[("stall-read", "header")])).unwrap();
        write(dev.as_mut(), R_AUX, AUX_CHANNEL, &mut v);
        assert_eq!(read_of(dev.as_mut(), R_AUX, &mut v), Reply::Stall);
        assert!(matches!(read_of(dev.as_mut(), R_PAYLOAD, &mut v), Reply::Data(_)));
        let mut dev = build(&opts(&[("stall-read", "payload")])).unwrap();
        write(dev.as_mut(), R_AUX, AUX_RATE, &mut v);
        assert!(matches!(read_of(dev.as_mut(), R_AUX, &mut v), Reply::Data(_)));
        assert_eq!(read_of(dev.as_mut(), R_PAYLOAD + 4, &mut v), Reply::Stall);
        // The ready bit comes after two reads, for each command.
        let mut dev = build(&opts(&[("busy", "2")])).unwrap();
        for _ in 0..2 {
            write(dev.as_mut(), R_AUX, AUX_CHANNEL, &mut v);
            assert_eq!(read(dev.as_mut(), R_AUX, &mut v), 1);
            assert_eq!(read(dev.as_mut(), R_AUX, &mut v), 1);
            assert_eq!(read(dev.as_mut(), R_AUX, &mut v), 0x0001_0401);
        }
        // The first run starts nothing, the second does; an attach
        // swallows one again.
        let mut dev = build(&opts(&[("swallow", "1")])).unwrap();
        for _ in 0..2 {
            configure(dev.as_mut(), &mut v);
            write(dev.as_mut(), R_CTRL, CTRL_RUN, &mut v);
            assert_eq!(dev.in_transfer(EP_SAMPLES, 4, &mut v), Reply::Nak);
            write(dev.as_mut(), R_CTRL, CTRL_STOP, &mut v);
            write(dev.as_mut(), R_CTRL, CTRL_RUN, &mut v);
            assert!(matches!(dev.in_transfer(EP_SAMPLES, 4, &mut v), Reply::Data(_)));
            dev.reset();
        }
        // Three transfers a run, the second of them a STALL.
        let mut dev = build(&opts(&[("transfers", "3"), ("stall-in", "2")])).unwrap();
        configure(dev.as_mut(), &mut v);
        write(dev.as_mut(), R_CTRL, CTRL_RUN, &mut v);
        assert_eq!(data(dev.in_transfer(EP_SAMPLES, 6, &mut v))[4..], [0, 0]);
        assert_eq!(dev.in_transfer(EP_SAMPLES, 4, &mut v), Reply::Stall);
        assert_eq!(data(dev.in_transfer(EP_SAMPLES, 2, &mut v)), [1, 0]);
        assert_eq!(dev.in_transfer(EP_SAMPLES, 4, &mut v), Reply::Nak);
        let mut dev = build(&opts(&[("transfers", "0")])).unwrap();
        configure(dev.as_mut(), &mut v);
        write(dev.as_mut(), R_CTRL, CTRL_RUN, &mut v);
        assert_eq!(dev.in_transfer(EP_SAMPLES, 4, &mut v), Reply::Nak);
        // What an old capture left is read while stopped, once an attach.
        let mut dev = build(&opts(&[("stale", "700")])).unwrap();
        assert_eq!(data(dev.in_transfer(EP_SAMPLES, 512, &mut v)).len(), 512);
        assert_eq!(data(dev.in_transfer(EP_SAMPLES, 512, &mut v)).len(), 188);
        assert_eq!(dev.in_transfer(EP_SAMPLES, 512, &mut v), Reply::Nak);
        dev.reset();
        assert_eq!(data(dev.in_transfer(EP_SAMPLES, 1024, &mut v)).len(), 700);
        assert!(v.is_empty());
    }

    #[test]
    fn an_attach_is_an_analyzer_plugged_in_again() {
        let mut dev = Slogic::default();
        let mut v = Violations::default();
        configure(&mut dev, &mut v);
        write(&mut dev, R_CTRL, CTRL_RUN, &mut v);
        dev.reset();
        assert!(!dev.streaming());
        assert_eq!((dev.mask(), dev.samplerate(), dev.dac(), dev.pattern()), (None, None, None, None));
        assert_eq!(dev.in_transfer(EP_SAMPLES, 512, &mut v), Reply::Nak);
    }
}
