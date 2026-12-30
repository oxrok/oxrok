// Counterpart in sigrok:
//   libsigrok/src/hardware/logic-boole-16/protocol.c,
//   libsigrok/src/hardware/logic-boole-16/protocol.h,
//   Copyright (C) 2026 Michael Walker
//   (libsigrok 95003926).
// This file is a port of the sigrok counterpart, GPL-3.0-or-later like it.

//! The Logic Boole 16 on USB: an FX3 in front of a Spartan-6, neither of
//! which keeps anything without power. `docs/protocol.md` of
//! <https://github.com/mgwalkerjr95/logic-boole-16> describes all of it.
//!
//! **Boot loader** (`04b4:00f3`, the FX3's ROM). Vendor request `A0`
//! writes and reads the FX3's memory: the address is `wValue` (low half)
//! and `wIndex` (high half), at most 4096 bytes a request. With no data
//! it jumps to the address, and the FX3 leaves USB. A firmware image is
//! `CY`, two flag bytes, sections of (length in 32-bit words, address,
//! data), a length of zero with the entry address, and the sum of all
//! data words ([`Image`]).
//!
//! **Firmware** (`04b4:00f1`, "Logic Boole" / "Logic Boole 16"). One
//! vendor interface with bulk IN endpoint `0x81`. Vendor requests to the
//! device:
//!
//! | Request | | |
//! |---|---|---|
//! | `B0` | in, 64 bytes | the status ([`Status`]) |
//! | `B3`, `B4`, `B5` | out | load the FPGA: begin, data (up to 4096 bytes), end |
//! | `BB` | in, 4 bytes | the board's mark: its revision |
//! | `C0` | out | start the slave FIFO interface |
//! | `C2` | out, `wValue` KB, `wIndex` buffers | start the stream |
//! | `C3` | out | stop the stream |
//! | `C4` | out, `wValue` 0 or 1 | RUN |
//! | `C5` | out | the end of the data: the last buffer, then an empty packet |
//! | `D0`, `D1` | out, in, `wValue` first register | the FPGA's registers |
//!
//! **Registers** (low byte first): `00`-`02` the design's id `4C 42 16`,
//! `03` its version, `04` the format (bit 0: run-length), `05` the status,
//! `08`-`0A` the divider (200 MS/s / (divider + 1)), `0C`-`0F` the two
//! thresholds as duty cycles of 4096, `10`-`14` the sample limit, `20` the
//! words of an FX3 buffer, `24`-`29` words written, `2A` flags, `2B` the
//! FIFO's size as a power of two, `2C` the fastest rate in MS/s, `2D` the
//! trigger stages the design has, `2E` the Raspberry Pi's lines, `30` the
//! capture clock, `31` stages in use, `32` words kept while waiting,
//! `34` the trigger's status, `36` words before the trigger's word,
//! `38`-`3B` the stages' modes, `40`-`7F` the stages (mask, value, rise,
//! fall, two lengths), `80`-`8F` the glitch filters.
//!
//! **Stream**: 32-bit words, each a 16-bit sample (bit 0 is A0, bit 8 is
//! B0) and in its upper half how many more sample periods the inputs
//! stayed so ([`Stream`]). With a trigger the FPGA keeps its newest words
//! while it waits and sends them when the trigger comes; register `36`
//! then says how many words came before the one that begins with the
//! trigger sample.

use super::LOG_TARGET;
use crate::core::{Error, Result};
use crate::usb::{ControlRequest, Transport, libusb_error_name};
use std::time::Duration;

pub const VID_BOOT: u16 = 0x04b4;
pub const PID_BOOT: u16 = 0x00f3;
pub const VID: u16 = 0x04b4;
pub const PID: u16 = 0x00f1;
pub const MANUFACTURER: &str = "Logic Boole";
pub const PRODUCT: &str = "Logic Boole 16";

pub const FIRMWARE: &str = "logic-boole-16-firmware.img";
pub const BITSTREAM: &str = "logic-boole-16-gateware.bin";
/// The largest files the driver reads.
pub const FIRMWARE_SIZE_MAX: usize = 1024 * 1024;
pub const BITSTREAM_SIZE_MAX: usize = 4 * 1024 * 1024;

pub const INTERFACE: u8 = 0;
pub const EP_IN: u8 = 0x81;
const TIMEOUT: Duration = Duration::from_millis(5000);
/// The most that the boot loader and the firmware take in one request.
const CHUNK_SIZE: usize = 4096;

pub const NUM_CHANNELS: usize = 16;
pub const NUM_PODS: usize = 2;

/// The oldest firmware the driver accepts.
pub const FW_VERSION_MIN: u32 = 3;
/// The oldest design of the FPGA that has the trigger.
pub const DESIGN_VERSION_MIN: u8 = 4;
/// The design from which register 2E (the Raspberry Pi's lines) exists.
const DESIGN_VERSION_PI: u8 = 5;

pub const REQ_BOOT_MEMORY: u8 = 0xa0;
pub const REQ_STATUS: u8 = 0xb0;
pub const REQ_FPGA_BEGIN: u8 = 0xb3;
pub const REQ_FPGA_DATA: u8 = 0xb4;
pub const REQ_FPGA_END: u8 = 0xb5;
pub const REQ_MARK: u8 = 0xbb;
pub const REQ_PORT_START: u8 = 0xc0;
pub const REQ_STREAM_START: u8 = 0xc2;
pub const REQ_STREAM_STOP: u8 = 0xc3;
pub const REQ_RUN: u8 = 0xc4;
pub const REQ_STREAM_END: u8 = 0xc5;
pub const REQ_REG_WRITE: u8 = 0xd0;
pub const REQ_REG_READ: u8 = 0xd1;

pub const STATUS_SIZE: usize = 64;
pub const STATUS_MAGIC: &[u8; 4] = b"LBC2";
/// Byte 7 of the status.
pub const FLAG_STREAM: u8 = 1 << 4;
pub const FLAG_RUN: u8 = 1 << 5;
pub const FLAG_FPGA_ANSWERS: u8 = 1 << 6;
/// The FPGA's DONE pin is the FX3's GPIO 27.
pub const PIN_DONE: u32 = 27;
/// The flags of the last load of the FPGA.
pub const CFG_READY: u16 = 1 << 2;
pub const CFG_CRC_ERROR: u16 = 1 << 3;
pub const CFG_DONE: u16 = 1 << 4;

pub const REG_ID: usize = 0x00;
pub const REG_VERSION: usize = 0x03;
pub const REG_CONTROL: usize = 0x04;
pub const REG_STATUS: usize = 0x05;
pub const REG_DIVIDER: usize = 0x08;
pub const REG_THRESHOLDS: usize = 0x0c;
pub const REG_LIMIT: usize = 0x10;
pub const REG_SAMPLES: usize = 0x18;
pub const REG_BURST: usize = 0x20;
pub const REG_WORDS: usize = 0x24;
pub const REG_FLAGS: usize = 0x2a;
pub const REG_FIFO_BITS: usize = 0x2b;
pub const REG_FASTEST: usize = 0x2c;
pub const REG_STAGES: usize = 0x2d;
pub const REG_PI_LINES: usize = 0x2e;
pub const REG_CLOCK: usize = 0x30;
pub const REG_STAGES_USED: usize = 0x31;
pub const REG_KEEP: usize = 0x32;
pub const REG_TRIGGER: usize = 0x34;
pub const REG_WORDS_BEFORE: usize = 0x36;
pub const REG_STAGE_MODE: usize = 0x38;
pub const REG_STAGE: usize = 0x40;
pub const REG_FILTERS: usize = 0x80;
/// What one read of the registers gets.
pub const REG_COUNT: usize = 0x40;
/// The design's id in registers 00 to 02.
pub const DESIGN_ID: [u8; 3] = [0x4c, 0x42, 0x16];

pub const CONTROL_RLE: u8 = 1 << 0;
/// Register 05.
pub const ST_LOCKED: u8 = 1 << 0;
pub const ST_DONE: u8 = 1 << 3;
pub const ST_OVERFLOW: u8 = 1 << 4;
/// Register 34.
pub const TRG_SENT: u8 = 1 << 1;

pub const MAX_STAGES: usize = 4;
pub const STAGE_SIZE: usize = 16;

/// The FX3's buffers for the stream: their size in KB, and how many.
pub const BUFFER_KB: u16 = 16;
pub const BUFFERS: u16 = 8;

/// The filter behind a threshold's PWM settles in 120 ms.
const SETTLE: Duration = Duration::from_millis(150);
pub const STATUS_POLL: Duration = Duration::from_millis(20);
/// How long the host waits for the firmware to appear on USB.
pub const RENUM_GONE: Duration = Duration::from_millis(300);
pub const RENUM_ROUND: Duration = Duration::from_millis(100);
/// The rounds of [`RENUM_ROUND`] that make up the C driver's 10 s.
pub const RENUM_ROUNDS: usize = 97;

pub const NUM_TRANSFERS: usize = 8;
/// On a backend that cuts a read at its own timeout: how long nothing
/// must follow a read that looks like the end of the data for it to be
/// that. More than libusb's 100 ms of a cut read, and a round after it.
pub const END_SETTLE: Duration = Duration::from_millis(300);
const TRANSFER_SIZE_MIN: u64 = 16 * 1024;
const TRANSFER_SIZE_MAX: u64 = 1024 * 1024;
/// Samples in one packet to the session.
pub const OUT_SAMPLES: usize = 256 * 1024;

pub const DEFAULT_SAMPLERATE: u64 = 1_000_000;
pub const DEFAULT_THRESHOLD: f64 = 1.65;
/// The rate with the divider at 0, until the design has said its own.
pub const FASTEST: u64 = 200_000_000;

/// `samplerates[]`: the board samples at 200 MS/s divided by a whole
/// number, and takes any such rate.
pub const SAMPLERATES: [u64; 22] = [
    100,
    200,
    500,
    1_000,
    2_000,
    5_000,
    10_000,
    20_000,
    50_000,
    100_000,
    200_000,
    500_000,
    1_000_000,
    2_000_000,
    5_000_000,
    10_000_000,
    20_000_000,
    25_000_000,
    40_000_000,
    50_000_000,
    100_000_000,
    200_000_000,
];

/// `thresholds[]`: half the logic voltage of 1.2 V, 1.8 V, 2.5 V, TTL,
/// 3.3 V, 5 V, then two for the V1.0.1 board, whose range goes to 6 V.
pub const THRESHOLDS: [f64; 8] = [0.6, 0.9, 1.25, 1.4, 1.65, 2.5, 4.0, 6.0];

/// A revision of the board: the scale of its thresholds
/// (`struct lb16_revision`).
#[derive(Debug, PartialEq)]
pub struct Revision {
    pub name: &'static str,
    /// What request `BB` gives for it.
    pub mark: u8,
    /// Volts at the probe for a duty of 4096.
    pub full_scale: f64,
    pub thr_min: f64,
    pub thr_max: f64,
}

/// The 2.495 V reference, a divider, and the probe's 866 k over 215 k.
const fn full_scale(divider: f64) -> f64 {
    2.495 * divider * (866.0 + 215.0) / 215.0
}

pub static REVISIONS: [Revision; 2] = [
    Revision {
        name: "V1.0.0",
        mark: 0,
        full_scale: full_scale(0.2494),
        thr_min: 0.3,
        thr_max: 3.0,
    },
    Revision { name: "V1.0.1", mark: 1, full_scale: full_scale(0.5), thr_min: 0.3, thr_max: 6.0 },
];

/// `lb16_revision_by_mark()`.
pub fn revision_by_mark(mark: u8) -> Option<&'static Revision> {
    REVISIONS.iter().find(|r| r.mark == mark)
}

/// `lb16_revision_by_name()`: `1.0.1`, with or without a `v` before it.
pub fn revision_by_name(name: &str) -> Option<&'static Revision> {
    let name = name.strip_prefix(['v', 'V']).unwrap_or(name);
    REVISIONS.iter().find(|r| r.name[1..].eq_ignore_ascii_case(name))
}

/// The revision a board is taken for when it does not say.
pub fn revision_default() -> &'static Revision {
    &REVISIONS[0]
}

fn rl16(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}

fn rl32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

/// One section of a firmware image: where it goes in the FX3's memory,
/// and where its data is in the file.
#[derive(Debug, PartialEq, Eq)]
pub struct Section {
    pub address: u32,
    pub data: std::ops::Range<usize>,
}

/// A firmware image for the FX3's RAM, checked (`walk_image()` without a
/// handle).
#[derive(Debug, PartialEq, Eq)]
pub struct Image {
    pub sections: Vec<Section>,
    pub entry: u32,
}

impl Image {
    /// Checks `img`, with the C driver's messages.
    pub fn parse(img: &[u8]) -> Result<Image> {
        let fail = |msg: String| {
            log::error!(target: LOG_TARGET, "{msg}");
            Err(Error::Firmware(msg))
        };
        let truncated = || fail("The firmware file is cut short.".into());
        if img.len() < 4 || &img[..2] != b"CY" {
            return fail("The firmware file is not an FX3 image.".into());
        }
        if img[2] & 1 != 0 || img[3] != 0xb0 {
            return fail("The firmware file is not an image for the FX3's RAM.".into());
        }
        let mut pos = 4usize;
        let mut sum = 0u32;
        let mut sections = Vec::new();
        let entry = loop {
            if pos + 8 > img.len() {
                return truncated();
            }
            let count = rl32(&img[pos..]) as usize;
            let address = rl32(&img[pos + 4..]);
            pos += 8;
            if count == 0 {
                break address;
            }
            if count > (img.len() - pos) / 4 {
                return truncated();
            }
            let length = count as u64 * 4;
            let at = u64::from(address);
            let in_ram = (0x4000_3000..0x4008_0000).contains(&at) && length <= 0x4008_0000 - at;
            let in_tcm = (0x100..0x4000).contains(&at) && length <= 0x4000 - at;
            if !in_ram && !in_tcm {
                return fail(format!(
                    "The firmware file has a section outside the FX3's memory, at {address:08x}."
                ));
            }
            let data = pos..pos + count * 4;
            for word in img[data.clone()].as_chunks::<4>().0 {
                sum = sum.wrapping_add(rl32(word));
            }
            pos = data.end;
            sections.push(Section { address, data });
        };
        if pos + 4 > img.len() {
            return truncated();
        }
        if rl32(&img[pos..]) != sum {
            return fail("The firmware file's checksum is wrong.".into());
        }
        Ok(Image { sections, entry })
    }
}

/// Whether `bits` is an FPGA bitstream: its sync word is within its first
/// 256 bytes.
pub fn is_bitstream(bits: &[u8]) -> bool {
    const SYNC: [u8; 4] = [0xaa, 0x99, 0x55, 0x66];
    bits[..bits.len().min(256)].windows(SYNC.len()).any(|w| w == SYNC)
}

/// The status, request `B0` (`struct lb16_status`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub fw_version: u32,
    pub flags: u8,
    pub pins: u64,
    pub cfg_bytes: u32,
    pub cfg_flags: u16,
    pub pib_errors: u32,
    /// The FPGA's register 05.
    pub fpga: u8,
}

impl Status {
    /// The 64 bytes as a status, or `None` when they do not begin `LBC2`.
    pub fn parse(raw: &[u8]) -> Option<Status> {
        if raw.len() < STATUS_SIZE || &raw[..4] != STATUS_MAGIC {
            return None;
        }
        Some(Status {
            fw_version: u32::from(rl16(&raw[4..])),
            flags: raw[7],
            pins: u64::from(rl32(&raw[24..])) | u64::from(rl32(&raw[28..])) << 32,
            cfg_bytes: rl32(&raw[32..]),
            cfg_flags: rl16(&raw[36..]),
            pib_errors: rl32(&raw[48..]),
            fpga: raw[63],
        })
    }

    /// The FPGA's DONE pin is high: it holds a design.
    pub fn done_pin(&self) -> bool {
        self.pins >> PIN_DONE & 1 != 0
    }

    /// A capture was left running.
    pub fn streaming(&self) -> bool {
        self.flags & (FLAG_STREAM | FLAG_RUN) != 0
    }
}

/// `lb16_get_status()` on a device that is open and no more: what the scan
/// asks.
pub fn status(t: &mut dyn Transport) -> Result<Status> {
    let raw = t.control_in(ControlRequest::vendor(REQ_STATUS, 0, 0), STATUS_SIZE, TIMEOUT);
    let raw = raw.inspect_err(|e| {
        log::debug!(
            target: LOG_TARGET,
            "Request {REQ_STATUS:02x} in failed: {}.",
            libusb_error_name(e)
        );
    })?;
    Status::parse(&raw).ok_or_else(|| {
        log::debug!(target: LOG_TARGET, "The device does not answer as the board's firmware.");
        Error::not_supported("the device does not answer as the board's firmware")
    })
}

/// `lb16_get_mark()`: what the firmware read off the board to tell its
/// revision.
pub fn mark(t: &mut dyn Transport) -> Result<u8> {
    let raw = t.control_in(ControlRequest::vendor(REQ_MARK, 0, 0), 4, TIMEOUT)?;
    if raw.len() != 4 {
        log::debug!(target: LOG_TARGET, "Request {REQ_MARK:02x} in failed: short.");
        return Err(Error::device("short mark"));
    }
    Ok(raw[0])
}

/// `lb16_nearest_samplerate()`: the rate the board has that is nearest,
/// `fastest / (divider + 1)`, and the divider.
pub fn nearest_samplerate(fastest: u64, rate: u64) -> (u64, u32) {
    let rate = rate.max(1);
    let n = ((fastest + rate / 2) / rate).clamp(1, 1 << 24);
    (fastest / n, (n - 1) as u32)
}

/// A threshold in volts as the duty cycle of its PWM, of 4096.
pub fn duty(threshold: f64, revision: &Revision) -> u16 {
    (threshold / revision.full_scale * 4096.0).round().clamp(0.0, 4095.0) as u16
}

/// What the design says of itself, from its first 64 registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Design {
    pub version: u8,
    pub num_stages: usize,
    pub fifo_words: u32,
    pub fastest: u64,
}

impl Design {
    pub fn of(regs: &[u8]) -> Design {
        Design {
            version: regs[REG_VERSION],
            num_stages: usize::from(regs[REG_STAGES]).min(MAX_STAGES),
            fifo_words: 1 << regs[REG_FIFO_BITS].min(20),
            fastest: match regs[REG_FASTEST] {
                0 => 100_000_000,
                mhz => u64::from(mhz) * 1_000_000,
            },
        }
    }
}

/// A capture as the board is told it (`lb16_acquisition_start()`'s
/// numbers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub rate: u64,
    pub divider: u32,
    /// The samples asked for, 0 for no limit.
    pub samples: u64,
    /// The FPGA's limit: with a trigger it counts from the trigger sample.
    pub post: u64,
    /// The words the FPGA keeps while it waits for the trigger.
    pub keep: u64,
    /// The samples before the trigger to pass on.
    pub pre: u64,
    /// With a trigger and a limit: the capture's length. 0: any.
    pub total: u64,
    pub stages: Vec<[u8; STAGE_SIZE]>,
    pub transfer_size: usize,
}

impl Plan {
    /// With a trigger the FPGA counts the limit from the trigger sample
    /// on. While it waits it keeps its newest words, at most the FIFO less
    /// 8, and a word holds one sample or more. So a trigger that comes
    /// early, or busy signals, leave fewer samples from before the trigger
    /// than were asked for. The capture is then made up to its length with
    /// samples after the trigger: the FPGA is asked for as many as that
    /// can take, and the capture is ended when it is whole.
    pub fn new(
        design: &Design,
        samplerate: u64,
        limit_samples: u64,
        limit_msec: u64,
        capture_ratio: u64,
        stages: Vec<[u8; STAGE_SIZE]>,
    ) -> Result<Plan> {
        let (rate, divider) = nearest_samplerate(design.fastest, samplerate);
        let mut samples = limit_samples;
        if limit_msec != 0 {
            let by_time = (limit_msec.saturating_mul(rate) / 1000).max(1);
            samples = if samples != 0 { samples.min(by_time) } else { by_time };
        }
        // As the C driver's unsigned arithmetic has it.
        let room = u64::from(design.fifo_words.wrapping_sub(8));
        let (mut pre, mut keep, mut total) = (0, 0, 0);
        if !stages.is_empty() && samples != 0 {
            pre = (samples.saturating_mul(capture_ratio) / 100).min(samples - 1);
            keep = pre.min(room);
            total = samples;
        } else if !stages.is_empty() {
            keep = room * capture_ratio / 100;
            pre = u64::MAX;
        }
        if samples >= 1 << 40 {
            log::error!(target: LOG_TARGET, "A capture has less than 2^40 samples.");
            return Err(Error::arg("a capture has less than 2^40 samples"));
        }
        // A read comes back when it is full: its size is what the fastest
        // signal fills in a few of the status polls.
        let size = rate * 4 * STATUS_POLL.as_millis() as u64 / 1000;
        let size = size.div_ceil(TRANSFER_SIZE_MIN) * TRANSFER_SIZE_MIN;
        Ok(Plan {
            rate,
            divider,
            samples,
            post: samples,
            keep,
            pre,
            total,
            stages,
            transfer_size: size.clamp(TRANSFER_SIZE_MIN, TRANSFER_SIZE_MAX) as usize,
        })
    }

    /// The registers written before a capture, in the C driver's order:
    /// the format, the divider, the limit, the words of an FX3 buffer,
    /// the capture clock with the stages in use and the words kept, each
    /// stage's mode and conditions, and zeros for the glitch filters and
    /// (from design version 5) the Raspberry Pi's lines.
    pub fn writes(&self, design_version: u8) -> Vec<(usize, Vec<u8>)> {
        let mut w = vec![
            (REG_CONTROL, vec![CONTROL_RLE]),
            (REG_DIVIDER, self.divider.to_le_bytes()[..3].to_vec()),
            (REG_LIMIT, self.post.to_le_bytes()[..5].to_vec()),
            (REG_BURST, (BUFFER_KB * 256).to_le_bytes().to_vec()),
        ];
        let keep = (self.keep as u16).to_le_bytes();
        w.push((REG_CLOCK, vec![0, self.stages.len() as u8, keep[0], keep[1]]));
        for (i, stage) in self.stages.iter().enumerate() {
            w.push((REG_STAGE_MODE + i, vec![0]));
            w.push((REG_STAGE + STAGE_SIZE * i, stage.to_vec()));
        }
        w.push((REG_FILTERS, vec![0; 16]));
        if design_version >= DESIGN_VERSION_PI {
            w.push((REG_PI_LINES, vec![0; 2]));
        }
        w
    }

    /// Whether the registers read back hold what [`Plan::writes`] wrote.
    pub fn taken(&self, regs: &[u8]) -> bool {
        regs[REG_CONTROL] == CONTROL_RLE
            && rl32(&regs[REG_DIVIDER..]) & 0xff_ffff == self.divider
            && u64::from(rl32(&regs[REG_LIMIT..])) == self.post & 0xffff_ffff
            && u64::from(regs[REG_LIMIT + 4]) == self.post >> 32
            && rl16(&regs[REG_BURST..]) == BUFFER_KB * 256
            && regs[REG_CLOCK] == 0
            && usize::from(regs[REG_STAGES_USED]) == self.stages.len()
            && u64::from(rl16(&regs[REG_KEEP..])) == self.keep
            && (0..self.stages.len()).all(|i| regs[REG_STAGE_MODE + i] == 0)
    }
}

/// What the stream's words become for the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Feed {
    /// Samples of 16 bits, low byte first.
    Samples(Vec<u8>),
    /// The trigger sample is the next one.
    Trigger,
}

/// Where a [`Stream`] passes its feeds on as they are made.
struct Deliver(Box<dyn FnMut(Feed) + Send>);

impl std::fmt::Debug for Deliver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Deliver")
    }
}

/// The stream's words as samples (`lb16_stream_*()`).
#[derive(Debug, Default)]
pub struct Stream {
    /// A word that a read ended in the middle of.
    carry: Vec<u8>,
    out: Vec<u8>,
    pub words_received: u64,
    pub samples_sent: u64,
    /// With a trigger: the words held until the FPGA has said which of
    /// them begins with the trigger sample.
    held: Option<Vec<u8>>,
    trigger_known: bool,
    /// Words before the trigger sample's word.
    words_before: usize,
    /// How many samples before the trigger to keep.
    pre_samples: u64,
    /// Samples at the stream's start to leave out.
    skip: u64,
    /// With a trigger: the capture's length. 0: any.
    total_samples: u64,
    /// That many samples have been passed on.
    pub complete: bool,
    mark_trigger: bool,
    /// The trigger sample's number in the stream.
    trigger_pos: u64,
    /// Samples of the stream seen so far.
    pos: u64,
    /// Feeds nobody was named for ([`Stream::deliver_to`]).
    feeds: Vec<Feed>,
    deliver: Option<Deliver>,
}

impl Stream {
    /// `lb16_stream_reset()`.
    pub fn new(plan: &Plan) -> Stream {
        Stream {
            held: (!plan.stages.is_empty()).then(Vec::new),
            pre_samples: plan.pre,
            total_samples: plan.total,
            ..Stream::default()
        }
    }

    /// The trigger's place is still asked for.
    pub fn waits_for_trigger(&self) -> bool {
        self.held.is_some() && !self.trigger_known
    }

    /// Names who gets each feed as it is made, as the C driver sends a
    /// packet to the session when it is full. A word stands for up to
    /// 65536 samples, so one read of quiet inputs is gigabytes of them:
    /// they must not wait for the read's last word in a queue here.
    pub fn deliver_to(&mut self, to: impl FnMut(Feed) + Send + 'static) {
        self.deliver = Some(Deliver(Box::new(to)));
    }

    /// The feeds made since the last call, when nobody was named for them.
    #[cfg(test)]
    pub fn take(&mut self) -> Vec<Feed> {
        std::mem::take(&mut self.feeds)
    }

    fn feed(&mut self, feed: Feed) {
        match &mut self.deliver {
            Some(to) => (to.0)(feed),
            None => self.feeds.push(feed),
        }
    }

    /// `flush_samples()`.
    fn flush(&mut self) {
        if self.out.is_empty() {
            return;
        }
        self.samples_sent += (self.out.len() / 2) as u64;
        let out = std::mem::replace(&mut self.out, Vec::with_capacity(OUT_SAMPLES * 2));
        self.feed(Feed::Samples(out));
    }

    /// `emit_words()`.
    fn emit(&mut self, words: &[u8]) {
        for w in words.as_chunks::<4>().0 {
            if self.mark_trigger && self.pos >= self.trigger_pos {
                self.flush();
                self.feed(Feed::Trigger);
                self.mark_trigger = false;
            }
            let mut n = u64::from(rl16(&w[2..])) + 1;
            self.pos += n;
            if self.skip != 0 {
                if self.skip >= n {
                    self.skip -= n;
                    continue;
                }
                n -= self.skip;
                self.skip = 0;
            }
            // The capture is as long as was asked for.
            if self.total_samples != 0 {
                let left = self.total_samples - self.samples_sent - (self.out.len() / 2) as u64;
                if n >= left {
                    n = left;
                    self.complete = true;
                }
            }
            while n != 0 {
                let k = n.min((OUT_SAMPLES - self.out.len() / 2) as u64);
                for _ in 0..k {
                    self.out.extend_from_slice(&w[..2]);
                }
                n -= k;
                if self.out.len() / 2 == OUT_SAMPLES {
                    self.flush();
                }
            }
        }
    }

    /// `held_samples()`: how many samples `count` words of `held` cover.
    fn covered(held: &[u8], count: usize) -> u64 {
        held.as_chunks::<4>().0.iter().take(count).map(|w| u64::from(rl16(&w[2..])) + 1).sum()
    }

    /// `release_held()`: passes on the words held back for the trigger,
    /// without the samples that are further before it than was asked for.
    fn release(&mut self, triggered: bool) {
        let Some(held) = self.held.take() else { return };
        let before = if triggered {
            let before = Self::covered(&held, self.words_before);
            self.trigger_pos = before;
            self.mark_trigger = true;
            before
        } else {
            Self::covered(&held, held.len() / 4)
        };
        self.skip = before.saturating_sub(self.pre_samples);
        self.emit(&held);
    }

    /// `take_words()`.
    fn words(&mut self, words: &[u8]) {
        self.words_received += (words.len() / 4) as u64;
        let Some(held) = self.held.as_mut() else { return self.emit(words) };
        held.extend_from_slice(words);
        if self.trigger_known && held.len() / 4 >= self.words_before {
            self.release(true);
        }
    }

    /// `lb16_stream_bytes()`: what a read brought.
    pub fn bytes(&mut self, mut data: &[u8]) {
        while !self.carry.is_empty() && self.carry.len() < 4 && !data.is_empty() {
            self.carry.push(data[0]);
            data = &data[1..];
        }
        if self.carry.len() == 4 {
            let word = std::mem::take(&mut self.carry);
            self.words(&word);
        }
        let whole = data.len() / 4 * 4;
        if whole != 0 {
            self.words(&data[..whole]);
        }
        self.carry.extend_from_slice(&data[whole..]);
    }

    /// `lb16_stream_trigger_known()`: the FPGA has said how many words
    /// came before the trigger sample's.
    pub fn trigger_known(&mut self, words_before: u16) {
        let Some(held) = &self.held else { return };
        if self.trigger_known {
            return;
        }
        self.trigger_known = true;
        self.words_before = usize::from(words_before);
        if held.len() / 4 >= self.words_before {
            self.release(true);
        }
    }

    /// `lb16_stream_finish()`. Words still held: the capture ended while
    /// it waited for its trigger.
    pub fn finish(&mut self) {
        self.release(false);
        self.flush();
    }
}

/// The board with its firmware running, or the FX3's boot loader.
pub struct Link {
    t: Box<dyn Transport>,
}

impl Link {
    pub fn new(t: Box<dyn Transport>) -> Self {
        Link { t }
    }

    pub fn transport(&mut self) -> &mut dyn Transport {
        self.t.as_mut()
    }

    pub fn into_transport(self) -> Box<dyn Transport> {
        self.t
    }

    /// `ctrl_out()`.
    pub fn ctrl_out(&mut self, request: u8, value: u16, index: u16, data: &[u8]) -> Result<()> {
        self.t
            .control_out(ControlRequest::vendor(request, value, index), data, TIMEOUT)
            .inspect_err(|e| {
                log::debug!(
                    target: LOG_TARGET,
                    "Request {request:02x} out failed: {}.",
                    libusb_error_name(e)
                );
            })
    }

    /// `ctrl_in()`: `len` bytes, no fewer.
    pub fn ctrl_in(&mut self, request: u8, value: u16, index: u16, len: usize) -> Result<Vec<u8>> {
        let (name, e) =
            match self.t.control_in(ControlRequest::vendor(request, value, index), len, TIMEOUT) {
                Ok(d) if d.len() == len => return Ok(d),
                Ok(d) => {
                    ("short", Error::Device(format!("short read: {} of {len} bytes", d.len())))
                }
                Err(e) => (libusb_error_name(&e), e),
            };
        log::debug!(target: LOG_TARGET, "Request {request:02x} in failed: {name}.");
        Err(e)
    }

    pub fn reg_read(&mut self, reg: usize, len: usize) -> Result<Vec<u8>> {
        self.ctrl_in(REQ_REG_READ, reg as u16, 0, len)
    }

    pub fn reg_write(&mut self, reg: usize, data: &[u8]) -> Result<()> {
        self.ctrl_out(REQ_REG_WRITE, reg as u16, 0, data)
    }

    /// `read_design()`: the FPGA's first 64 registers, if it runs the
    /// standard design.
    pub fn read_design(&mut self) -> Result<Vec<u8>> {
        let regs = self.reg_read(0, REG_COUNT)?;
        if regs[REG_ID..REG_ID + 3] != DESIGN_ID {
            return Err(Error::not_supported("the FPGA does not run the board's design"));
        }
        Ok(regs)
    }

    /// `lb16_upload_firmware()` on an open boot loader: the sections
    /// written to the FX3's RAM and read back, then the jump, which the
    /// FX3 does not answer as it leaves USB.
    pub fn upload_firmware(&mut self, img: &[u8], image: &Image) -> Result<()> {
        for section in &image.sections {
            let data = &img[section.data.clone()];
            for (i, chunk) in data.chunks(CHUNK_SIZE).enumerate() {
                let at = section.address + (i * CHUNK_SIZE) as u32;
                let (low, high) = (at as u16, (at >> 16) as u16);
                let written = self.ctrl_out(REQ_BOOT_MEMORY, low, high, chunk).and_then(|()| {
                    let back = self.ctrl_in(REQ_BOOT_MEMORY, low, high, chunk.len())?;
                    if back == chunk { Ok(()) } else { Err(Error::device("read back differs")) }
                });
                if let Err(e) = written {
                    log::error!(
                        target: LOG_TARGET,
                        "The firmware could not be written at {at:08x}."
                    );
                    return Err(e);
                }
            }
        }
        log::info!(target: LOG_TARGET, "Firmware written; starting it.");
        let jump =
            ControlRequest::vendor(REQ_BOOT_MEMORY, image.entry as u16, (image.entry >> 16) as u16);
        let _ = self.t.control_out(jump, &[], Duration::from_millis(1000));
        Ok(())
    }

    /// `lb16_get_status()`.
    pub fn status(&mut self) -> Result<Status> {
        status(self.t.as_mut())
    }

    /// The status as a capture's poll asks for it: with 1 s to answer,
    /// and as its bytes.
    pub fn poll_status(&mut self) -> Result<Vec<u8>> {
        let d = self.t.control_in(
            ControlRequest::vendor(REQ_STATUS, 0, 0),
            STATUS_SIZE,
            Duration::from_millis(1000),
        )?;
        if d.len() == STATUS_SIZE { Ok(d) } else { Err(Error::device("short status")) }
    }

    /// `stop_stream()`: ends a capture that a program left running, RUN
    /// low and the stream stopped.
    pub fn stop_stream(&mut self) {
        let _ = self.ctrl_out(REQ_RUN, 0, 0, &[]);
        let _ = self.ctrl_out(REQ_STREAM_STOP, 0, 0, &[]);
    }

    /// `load_fpga()`.
    pub fn load_fpga(&mut self, bits: &[u8]) -> Result<()> {
        let fail = |msg: &str| {
            log::error!(target: LOG_TARGET, "{msg}");
            Err(Error::device(msg))
        };
        if !is_bitstream(bits) {
            let msg = format!("{BITSTREAM} is not an FPGA bitstream.");
            log::error!(target: LOG_TARGET, "{msg}");
            return Err(Error::Firmware(msg));
        }
        log::info!(target: LOG_TARGET, "Loading the FPGA with {BITSTREAM}.");
        let ready = self.ctrl_out(REQ_FPGA_BEGIN, 0, 0, &[]).and_then(|()| self.status());
        if !ready.is_ok_and(|st| st.cfg_flags & CFG_READY != 0) {
            return fail("The FPGA did not get ready for its configuration.");
        }
        for chunk in bits.chunks(CHUNK_SIZE) {
            if self.ctrl_out(REQ_FPGA_DATA, 0, 0, chunk).is_err() {
                return fail("The bitstream could not be sent.");
            }
        }
        self.ctrl_out(REQ_FPGA_END, 0, 0, &[])?;
        let st = self.status()?;
        if st.cfg_flags & CFG_CRC_ERROR != 0 {
            return fail("The FPGA found a CRC error in the bitstream.");
        }
        if st.cfg_bytes as usize != bits.len() || st.cfg_flags & CFG_DONE == 0 || !st.done_pin() {
            return fail("The FPGA did not start after its configuration.");
        }
        std::thread::sleep(Duration::from_millis(50));
        let Ok(regs) = self.read_design() else {
            return fail("The FPGA is configured, but does not answer as the board's design.");
        };
        if regs[REG_STATUS] & ST_LOCKED == 0 {
            return fail("The FPGA is configured, but its clock did not start.");
        }
        Ok(())
    }

    /// `lb16_set_thresholds()`: the two duty cycles, written when the
    /// FPGA has others, and read back once the PWM's filter has settled.
    pub fn set_thresholds(
        &mut self,
        thresholds: [f64; NUM_PODS],
        revision: &Revision,
    ) -> Result<()> {
        let mut want = [0u8; 4];
        for (pod, volts) in thresholds.iter().enumerate() {
            want[2 * pod..2 * pod + 2].copy_from_slice(&duty(*volts, revision).to_le_bytes());
        }
        let regs = self.read_design()?;
        if regs[REG_THRESHOLDS..REG_THRESHOLDS + 4] == want {
            return Ok(());
        }
        self.reg_write(REG_THRESHOLDS, &want)?;
        std::thread::sleep(SETTLE);
        if !self.read_design().is_ok_and(|regs| regs[REG_THRESHOLDS..REG_THRESHOLDS + 4] == want) {
            log::error!(target: LOG_TARGET, "The FPGA did not take the thresholds.");
            return Err(Error::device("the FPGA did not take the thresholds"));
        }
        Ok(())
    }

    /// The registers of a capture written, read back and compared, then
    /// the stream started with RUN still low.
    pub fn arm(&mut self, plan: &Plan, design_version: u8) -> Result<()> {
        // Every register is written, also after one failed, as in C.
        let mut written = Ok(());
        for (reg, data) in plan.writes(design_version) {
            written = written.and(self.reg_write(reg, &data));
        }
        written?;
        let regs = self.read_design()?;
        let mut taken = plan.taken(&regs);
        for (i, stage) in plan.stages.iter().enumerate() {
            if !taken {
                break;
            }
            taken = self
                .reg_read(REG_STAGE + STAGE_SIZE * i, STAGE_SIZE)
                .is_ok_and(|back| back == stage);
        }
        if !taken {
            log::error!(target: LOG_TARGET, "The FPGA did not take the capture's settings.");
            return Err(Error::device("the FPGA did not take the capture's settings"));
        }
        let started = self
            .ctrl_out(REQ_PORT_START, 0, 0, &[])
            .and_then(|()| self.ctrl_out(REQ_STREAM_STOP, 0, 0, &[]))
            .and_then(|()| self.ctrl_out(REQ_STREAM_START, BUFFER_KB, BUFFERS, &[]));
        started.inspect_err(|_| {
            log::error!(target: LOG_TARGET, "The board did not start its stream.");
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A firmware image of `sections`, entered at `entry`.
    pub(crate) fn image(sections: &[(u32, &[u8])], entry: u32) -> Vec<u8> {
        let mut img = b"CY\x1c\xb0".to_vec();
        let mut sum = 0u32;
        for (address, data) in sections {
            img.extend_from_slice(&(data.len() as u32 / 4).to_le_bytes());
            img.extend_from_slice(&address.to_le_bytes());
            img.extend_from_slice(data);
            for w in data.as_chunks::<4>().0 {
                sum = sum.wrapping_add(rl32(w));
            }
        }
        img.extend_from_slice(&0u32.to_le_bytes());
        img.extend_from_slice(&entry.to_le_bytes());
        img.extend_from_slice(&sum.to_le_bytes());
        img
    }

    fn design() -> Design {
        Design { version: 5, num_stages: 4, fifo_words: 8192, fastest: FASTEST }
    }

    fn word(sample: u16, more: u16) -> [u8; 4] {
        let (s, m) = (sample.to_le_bytes(), more.to_le_bytes());
        [s[0], s[1], m[0], m[1]]
    }

    fn samples(values: &[u16]) -> Feed {
        Feed::Samples(values.iter().flat_map(|v| v.to_le_bytes()).collect())
    }

    #[test]
    fn revisions_by_name_and_mark() {
        assert_eq!(revision_by_name("1.0.1").unwrap().name, "V1.0.1");
        assert_eq!(revision_by_name("v1.0.0").unwrap().name, "V1.0.0");
        assert_eq!(revision_by_name("V1.0.1").unwrap().mark, 1);
        assert!(revision_by_name("2.0").is_none());
        assert!(revision_by_name("").is_none());
        assert_eq!(revision_by_mark(1).unwrap().name, "V1.0.1");
        assert!(revision_by_mark(0xff).is_none());
        // The table of docs/protocol.md.
        assert!((REVISIONS[0].full_scale - 3.1287).abs() < 0.0001);
        assert!((REVISIONS[1].full_scale - 6.2723).abs() < 0.0001);
        assert_eq!(duty(1.65, &REVISIONS[0]), 2160);
        assert_eq!(duty(1.65, &REVISIONS[1]), 1077);
        assert_eq!(duty(100.0, &REVISIONS[0]), 4095);
    }

    #[test]
    fn rates_are_the_fastest_divided() {
        assert_eq!(nearest_samplerate(FASTEST, 200_000_000), (200_000_000, 0));
        assert_eq!(nearest_samplerate(FASTEST, 1_000_000), (1_000_000, 199));
        // 3 MHz is not 200 MHz / n: the nearest is 200 / 67.
        assert_eq!(nearest_samplerate(FASTEST, 3_000_000), (2_985_074, 66));
        assert_eq!(nearest_samplerate(FASTEST, 0), (11, (1 << 24) - 1));
        assert_eq!(nearest_samplerate(100_000_000, 200_000_000), (100_000_000, 0));
        for rate in SAMPLERATES {
            assert_eq!(nearest_samplerate(FASTEST, rate).0, rate);
        }
    }

    #[test]
    fn an_image_is_checked() {
        let data = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let img = image(&[(0x4000_3000, &data), (0x100, &data[..4])], 0x4000_3000);
        let parsed = Image::parse(&img).unwrap();
        assert_eq!(parsed.entry, 0x4000_3000);
        assert_eq!(parsed.sections.len(), 2);
        assert_eq!(&img[parsed.sections[0].data.clone()], &data);
        assert_eq!(parsed.sections[1].address, 0x100);

        let text = |img: &[u8]| Image::parse(img).unwrap_err().to_string();
        assert!(text(b"XY\x1c\xb0").contains("not an FX3 image"));
        assert!(text(b"CY").contains("not an FX3 image"));
        assert!(text(b"CY\x1d\xb0").contains("for the FX3's RAM"));
        assert!(text(b"CY\x1c\xb2").contains("for the FX3's RAM"));
        // One bit changed in the data: the sum no longer holds.
        let mut bad = img.clone();
        bad[12] ^= 1;
        assert!(text(&bad).contains("checksum is wrong"));
        // Cut short anywhere.
        for len in 4..img.len() {
            assert!(text(&img[..len]).contains("cut short"), "{len} bytes");
        }
        // Sections outside the FX3's memory, and one that would wrap.
        for (address, len) in
            [(0x4000_2ffcu32, 4usize), (0x4007_fffc, 8), (0x3ffc, 8), (0xfc, 4), (0xffff_fffc, 8)]
        {
            let img = image(&[(address, &data[..len])], 0);
            assert!(text(&img).contains("outside the FX3's memory"), "{address:08x}");
        }
        assert!(Image::parse(&image(&[(0x4007_fffc, &data[..4])], 0)).is_ok());
        assert!(Image::parse(&image(&[(0x3ffc, &data[..4])], 0)).is_ok());
    }

    #[test]
    fn a_bitstream_has_its_sync_word_near_its_start() {
        let mut bits = vec![0xffu8; 300];
        assert!(!is_bitstream(&bits));
        bits[252..256].copy_from_slice(&[0xaa, 0x99, 0x55, 0x66]);
        assert!(is_bitstream(&bits));
        bits[252] = 0;
        bits[253..257].copy_from_slice(&[0xaa, 0x99, 0x55, 0x66]);
        assert!(!is_bitstream(&bits));
        assert!(!is_bitstream(&[0xaa, 0x99, 0x55]));
        assert!(is_bitstream(&[0xaa, 0x99, 0x55, 0x66]));
    }

    #[test]
    fn the_status_is_read_from_its_offsets() {
        let mut raw = [0u8; 64];
        assert!(Status::parse(&raw).is_none());
        raw[..4].copy_from_slice(b"LBC2");
        raw[4] = 3;
        raw[7] = FLAG_RUN | FLAG_FPGA_ANSWERS;
        raw[27] = 0x08; // GPIO 27
        raw[32..36].copy_from_slice(&340_604u32.to_le_bytes());
        raw[36] = (CFG_READY | CFG_DONE) as u8;
        raw[48] = 2;
        raw[63] = ST_DONE;
        let st = Status::parse(&raw).unwrap();
        assert_eq!(st.fw_version, 3);
        assert!(st.done_pin() && st.streaming());
        assert_eq!((st.cfg_bytes, st.cfg_flags, st.pib_errors), (340_604, 0x14, 2));
        assert_eq!(st.fpga, ST_DONE);
        assert!(Status::parse(&raw[..63]).is_none());
    }

    #[test]
    fn a_plan_without_a_trigger() {
        let p = Plan::new(&design(), 1_000_000, 5000, 0, 20, Vec::new()).unwrap();
        assert_eq!(
            (p.rate, p.divider, p.post, p.keep, p.pre, p.total),
            (1_000_000, 199, 5000, 0, 0, 0)
        );
        assert_eq!(p.transfer_size, 80_000usize.div_ceil(16384) * 16384);
        // The time limit when it is the shorter.
        let p = Plan::new(&design(), 1_000_000, 5000, 2, 0, Vec::new()).unwrap();
        assert_eq!(p.post, 2000);
        let p = Plan::new(&design(), 100, 0, 1, 0, Vec::new()).unwrap();
        assert_eq!((p.post, p.transfer_size), (1, 16384));
        let p = Plan::new(&design(), 200_000_000, 0, 0, 0, Vec::new()).unwrap();
        assert_eq!((p.post, p.transfer_size), (0, 1024 * 1024));
        assert!(Plan::new(&design(), 1_000_000, 1 << 40, 0, 0, Vec::new()).is_err());
        let w = p.writes(5);
        assert_eq!(
            w,
            [
                (0x04, vec![1]),
                (0x08, vec![0, 0, 0]),
                (0x10, vec![0; 5]),
                (0x20, vec![0, 0x10]),
                (0x30, vec![0; 4]),
                (0x80, vec![0; 16]),
                (0x2e, vec![0; 2]),
            ]
        );
        assert_eq!(p.writes(4).len(), 6);
    }

    #[test]
    fn a_plan_with_a_trigger() {
        let stage = [0xaau8; 16];
        let p = Plan::new(&design(), 1_000_000, 1000, 0, 20, vec![stage]).unwrap();
        assert_eq!((p.post, p.keep, p.pre, p.total), (1000, 200, 200, 1000));
        // All of it before the trigger: one sample is the trigger's.
        let p = Plan::new(&design(), 1_000_000, 1000, 0, 100, vec![stage]).unwrap();
        assert_eq!((p.keep, p.pre), (999, 999));
        // No more words than the FIFO keeps.
        let p = Plan::new(&design(), 1_000_000, 100_000, 0, 50, vec![stage]).unwrap();
        assert_eq!((p.keep, p.pre), (8184, 50_000));
        // No limit: a share of the FIFO, and every sample before.
        let p = Plan::new(&design(), 1_000_000, 0, 0, 50, vec![stage, stage]).unwrap();
        assert_eq!((p.post, p.keep, p.pre, p.total), (0, 4092, u64::MAX, 0));
        let w = p.writes(4);
        assert_eq!(w[4], (0x30, vec![0, 2, 0xfc, 0x0f]));
        assert_eq!(w[5], (0x38, vec![0]));
        assert_eq!(w[6], (0x40, stage.to_vec()));
        assert_eq!(w[7], (0x39, vec![0]));
        assert_eq!(w[8], (0x50, stage.to_vec()));
        assert_eq!(w[9].0, 0x80);
        let mut regs = vec![0u8; 64];
        for (reg, data) in &w {
            if *reg < 0x40 {
                regs[*reg..*reg + data.len()].copy_from_slice(data);
            }
        }
        assert!(p.taken(&regs));
        for reg in [0x04, 0x08, 0x10, 0x14, 0x21, 0x30, 0x31, 0x33, 0x39] {
            let mut other = regs.clone();
            other[reg] ^= 0x40;
            assert!(!p.taken(&other), "register {reg:02x}");
        }
    }

    #[test]
    fn words_become_samples() {
        let plan = Plan::new(&design(), 1_000_000, 0, 0, 0, Vec::new()).unwrap();
        let mut s = Stream::new(&plan);
        let mut data = Vec::new();
        data.extend(word(0x0001, 0));
        data.extend(word(0x8002, 2));
        data.extend(word(0x0003, 0));
        // A read that ends in the middle of a word, in every place.
        for cut in 0..=data.len() {
            let mut s = Stream::new(&plan);
            s.bytes(&data[..cut]);
            s.bytes(&data[cut..]);
            s.finish();
            assert_eq!(s.take(), [samples(&[1, 0x8002, 0x8002, 0x8002, 3])], "cut at {cut}");
            assert_eq!((s.words_received, s.samples_sent), (3, 5));
        }
        // A byte at a time.
        for b in &data {
            s.bytes(&[*b]);
        }
        assert_eq!(s.take(), [], "samples wait for a full packet or the end");
        s.finish();
        assert_eq!(s.take(), [samples(&[1, 0x8002, 0x8002, 0x8002, 3])]);
    }

    #[test]
    fn packets_are_passed_on_as_they_fill_not_at_the_reads_end() {
        use std::sync::{Arc, Mutex};
        let plan = Plan::new(&design(), 1_000_000, 0, 0, 0, Vec::new()).unwrap();
        let mut s = Stream::new(&plan);
        let got = Arc::new(Mutex::new(Vec::new()));
        let to = Arc::clone(&got);
        s.deliver_to(move |feed| {
            let Feed::Samples(bytes) = feed else { panic!() };
            to.lock().unwrap().push(bytes.len());
        });
        // One read of 64 words of quiet inputs: 16 packets of 256k
        // samples, none of them kept here.
        s.bytes(&word(7, 0xffff).repeat(64));
        assert_eq!(*got.lock().unwrap(), [OUT_SAMPLES * 2; 16]);
        assert_eq!(s.take(), []);
        assert_eq!(s.out, [0u8; 0]);
    }

    #[test]
    fn a_packet_holds_256k_samples() {
        let plan = Plan::new(&design(), 1_000_000, 0, 0, 0, Vec::new()).unwrap();
        let mut s = Stream::new(&plan);
        for _ in 0..5 {
            s.bytes(&word(7, 0xffff));
        }
        let feeds = s.take();
        assert_eq!(feeds.len(), 1);
        let Feed::Samples(first) = &feeds[0] else { panic!() };
        assert_eq!(first.len(), OUT_SAMPLES * 2);
        s.finish();
        let Feed::Samples(rest) = &s.take()[0] else { panic!() };
        assert_eq!(rest.len(), (5 * 65536 - OUT_SAMPLES) * 2);
        assert_eq!(s.samples_sent, 5 * 65536);
    }

    fn triggered(limit: u64, ratio: u64) -> Stream {
        Stream::new(&Plan::new(&design(), 1_000_000, limit, 0, ratio, vec![[0; 16]]).unwrap())
    }

    #[test]
    fn held_words_wait_for_the_triggers_place() {
        // 10 samples, 4 of them before the trigger.
        let mut s = triggered(10, 40);
        assert!(s.waits_for_trigger());
        // Three words of 3 samples before the trigger's word, then it.
        for v in 1..=3 {
            s.bytes(&word(v, 2));
        }
        s.bytes(&word(9, 1));
        assert_eq!(s.take(), []);
        s.trigger_known(3);
        assert!(!s.waits_for_trigger());
        // Of the 9 samples before, the last 4; the marker; the trigger's.
        s.bytes(&word(10, 9));
        s.finish();
        assert_eq!(
            s.take(),
            [samples(&[2, 3, 3, 3]), Feed::Trigger, samples(&[9, 9, 10, 10, 10, 10])]
        );
        assert!(s.complete);
        assert_eq!((s.words_received, s.samples_sent), (5, 10));
    }

    #[test]
    fn the_triggers_place_may_come_before_its_words() {
        let mut s = triggered(4, 50);
        s.bytes(&word(1, 0));
        s.trigger_known(2);
        // Known again changes nothing.
        s.trigger_known(0);
        assert_eq!(s.take(), []);
        s.bytes(&word(2, 0));
        s.bytes(&word(3, 5));
        s.finish();
        assert_eq!(s.take(), [samples(&[1, 2]), Feed::Trigger, samples(&[3, 3])]);
        assert!(s.complete);
    }

    #[test]
    fn a_capture_that_ended_waiting_gives_its_last_samples() {
        let mut s = triggered(4, 50);
        for v in 1..=5 {
            s.bytes(&word(v, 0));
        }
        s.finish();
        // No trigger: the two samples the ratio allows before one.
        assert_eq!(s.take(), [samples(&[4, 5])]);
        // With no limit, all that was kept.
        let mut s = triggered(0, 50);
        for v in 1..=3 {
            s.bytes(&word(v, 0));
        }
        s.finish();
        assert_eq!(s.take(), [samples(&[1, 2, 3])]);
        assert!(!s.complete);
    }

    #[test]
    fn a_trigger_with_no_limit_keeps_everything_before() {
        let mut s = triggered(0, 50);
        s.bytes(&word(1, 1));
        s.bytes(&word(2, 0));
        s.trigger_known(1);
        s.bytes(&word(3, 0));
        s.finish();
        assert_eq!(s.take(), [samples(&[1, 1]), Feed::Trigger, samples(&[2, 3])]);
    }
}
