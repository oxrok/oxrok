// Copyright (C) 2026 Miguel Angel Ajo Pelayo <miguelangel@ajo.es>
// SPDX-License-Identifier: GPL-3.0-or-later OR Apache-2.0

//! The Near Field Supply Logic Boole 16 as libsigrok's `logic-boole-16`
//! driver sees it: a Cypress FX3 that takes its firmware from the host
//! and comes back under other ids, an FPGA that takes its design through
//! the firmware, a file of registers behind two vendor requests, a
//! trigger in the FPGA, and a stream of run-length words.
//!
//! The facts are the maker's: `docs/protocol.md` of
//! <https://github.com/mgwalkerjr95/logic-boole-16> (the requests, the
//! status, the registers, the stream, the steps of a capture) and the C
//! driver (`api.c`, `protocol.c`, `protocol.h`). No board and no
//! recording of one was at hand, so nothing here was compared with the
//! hardware. What neither source pins down is marked "assumed" (the
//! model's choice) or "invented" (made-up content).
//!
//! **Before the firmware** the FX3 is `04b4:00f3`, the boot loader of its
//! ROM, with no strings and one interface without endpoints (assumed).
//! Vendor request `A0` writes its memory (OUT) and reads it back (IN):
//! the address is `wValue` (low half) and `wIndex` (high half), at most
//! 4096 bytes a request. `A0` OUT with no data jumps to the address: the
//! FX3 leaves USB and returns as the firmware's device. The model holds
//! the upload to the stand-in image ([`fx3_image`]) part by part, and the
//! jump to its entry; `dead=1` is an FX3 that does not return.
//!
//! **The firmware's device** is `04b4:00f1`, manufacturer `Logic Boole`,
//! product `Logic Boole 16` (`product=TEXT` for another device with the
//! SDK examples' ids), a serial number of 16 hexadecimal digits
//! (`serial=0`: none), release 03 and the firmware's version, one vendor
//! interface with bulk endpoint 0x81. The real board is a USB 3 device;
//! the emulator offers high speed only, so the endpoint has 512 byte
//! packets (an emulation artifact: the status says speed 2, and the end
//! of the data is told by this packet size). The firmware that returns to
//! the boot loader after 30 s without a request is not modelled: nothing
//! here goes by the clock.
//!
//! The requests are those of the protocol's table: `B0` the 64 byte
//! status, `B3` `B4` `B5` the FPGA's load, `BB` the board's mark
//! (`mark=N`, `mark=none` stalls it as firmware 2 does), `C0` the
//! interface, `C2` `C3` the stream, `C4` RUN, `C5` the end of the data,
//! `D0` `D1` the registers. A request the driver never sends (`B6` to
//! `BA`, `C1`) is flagged and stalled. The FPGA takes the stand-in
//! bitstream ([`bitstream`]) and then runs design version `design=N` (5);
//! any other bytes end as a CRC error (assumed: what the real FPGA makes
//! of a wrong file depends on the file). `fpga=1` starts with the design
//! loaded, `flashed=1` with the firmware running.
//!
//! **A capture.** The registers are taken as RUN rises. The inputs are
//! invented: a 16-bit counter that goes up every `period=N` samples (4),
//! or `period=0` for inputs that never change, so a word covers `period`
//! samples, or 65536 of quiet ones. With stages in use the model looks
//! for the trigger sample in the first 2^20 samples (kind 0 stages only,
//! which is all the driver writes), keeps the newest words of before it
//! as register 32 says, and begins a word at the trigger sample. With a
//! limit the whole capture is made as RUN rises and the FPGA is done at
//! once (an emulation artifact: a capture takes no time, so the first
//! status poll ends it under either tool). With no limit, `burst=N` words
//! (4096) come at each status poll until RUN falls. A trigger that does
//! not come leaves the capture waiting; when RUN falls the newest words
//! arrive, as if the capture had waited 2^20 samples.
//!
//! The FX3 passes on full buffers of the size `C2` set, so a read
//! completes when it is full; `C5` passes the part-filled buffer and then
//! an empty packet, which ends the read that the data ended on a full
//! packet of, or the next one.
//!
//! **Faults**, none by default: `stall=REQUEST[:N]` (hexadecimal request,
//! every time or the Nth), `deaf=REGISTER` (a register that keeps what it
//! had), `corrupt=1` (the boot loader reads back other bytes), `dead=1`,
//! `not_ready=1` (`INIT_B` does not rise at `B3`), `no_done=1` (DONE does
//! not rise at `B5`), `unlocked=1` (the design's clock does not start),
//! `busy=1` (the writer's state is not 0), `running=1` (a capture was
//! left running), `no_end=1` (`C5` passes nothing), `pib=N` (errors at
//! the parallel port), `lost=N` (the FPGA counts N more words than
//! arrive), `thrown=1` (register 2A bit 0), `overflow=N` (sampling stops
//! after N words), `stall_in=1` (the first read that data would end
//! gets a STALL, once, and its data is lost: an emulation artifact, as a
//! real STALL halts the endpoint until it is cleared).

use crate::descriptor::{self, DeviceDescriptor};
use crate::model::{Descriptors, DeviceModel, Reply, Setup, Speed, VENDOR, Violations};
use crate::shells::ezusb;
use crate::{Error, Result};

/// The model name.
pub const NAME: &str = "logic-boole-16";
/// One line for `oxrok-emu list`.
pub const ABOUT: &str = "Near Field Supply Logic Boole 16 (04b4:00f3 FX3 boot loader, renumerates \
                         as 04b4:00f1; flashed= fpga= design= fw= mark= product= serial= fastest= \
                         stages= period= burst= and faults)";

/// The boot loader's ids.
pub const BOOT_ID: (u16, u16) = (0x04b4, 0x00f3);
/// The firmware's ids.
pub const ID: (u16, u16) = (0x04b4, 0x00f1);
/// The firmware stand-in's name, and the bytes of its two sections.
pub const FIRMWARE: (&str, usize, usize) = ("logic-boole-16-firmware.img", 10_000, 256);
/// Where the two sections go: the FX3's RAM, and its TCM.
pub const FIRMWARE_BASE: (u32, u32) = (0x4000_3000, 0x100);
/// The bitstream stand-in's name and size.
pub const BITSTREAM: (&str, usize) = ("logic-boole-16-gateware.bin", 20_000);

const PACKET: usize = 512;
const PART_MAX: usize = 4096;
const SERIAL: &str = "0123456789ABCDEF";
/// Samples the model looks through for a trigger.
const HORIZON: u64 = 1 << 20;
/// The most words one capture is made of at once.
const WORDS_MAX: u64 = 1 << 22;

const FLAG_STARTED: u8 = 1 << 3;
const FLAG_STREAM: u8 = 1 << 4;
const FLAG_RUN: u8 = 1 << 5;
const FLAG_FPGA: u8 = 1 << 6;

const CFG_INIT_LOW: u16 = 1 << 0;
const CFG_DONE_LOW: u16 = 1 << 1;
const CFG_READY: u16 = 1 << 2;
const CFG_CRC: u16 = 1 << 3;
const CFG_DONE: u16 = 1 << 4;
const CFG_ENDED: u16 = 1 << 5;

const ST_LOCKED: u8 = 1 << 0;
const ST_RUN: u8 = 1 << 1;
const ST_DONE: u8 = 1 << 3;
const ST_OVERFLOW: u8 = 1 << 4;

/// The firmware stand-in: `CY`, two flag bytes, a section for the FX3's
/// RAM and one for its TCM (SHA-256 blocks of the file's name,
/// `tools/emu-firmware.sh`'s scheme), the entry, and the sum of all data
/// words. `tools/emu/logic-boole-16.sh` writes the same bytes.
pub fn fx3_image() -> Vec<u8> {
    let payload = ezusb::standin(FIRMWARE.0, FIRMWARE.1 + FIRMWARE.2);
    let (ram, tcm) = payload.split_at(FIRMWARE.1);
    let mut out = b"CY\x1c\xb0".to_vec();
    let mut sum = 0u32;
    for (address, data) in [(FIRMWARE_BASE.0, ram), (FIRMWARE_BASE.1, tcm)] {
        out.extend_from_slice(&(data.len() as u32 / 4).to_le_bytes());
        out.extend_from_slice(&address.to_le_bytes());
        out.extend_from_slice(data);
        for w in data.as_chunks::<4>().0 {
            sum = sum.wrapping_add(u32::from_le_bytes(*w));
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&FIRMWARE_BASE.0.to_le_bytes());
    out.extend_from_slice(&sum.to_le_bytes());
    out
}

/// What the driver writes of [`fx3_image`], in its order: each section in
/// parts of at most 4096 bytes.
fn fx3_parts() -> Vec<(u32, Vec<u8>)> {
    let payload = ezusb::standin(FIRMWARE.0, FIRMWARE.1 + FIRMWARE.2);
    let (ram, tcm) = payload.split_at(FIRMWARE.1);
    let mut parts = Vec::new();
    for (address, data) in [(FIRMWARE_BASE.0, ram), (FIRMWARE_BASE.1, tcm)] {
        for (i, c) in data.chunks(PART_MAX).enumerate() {
            parts.push((address + (i * PART_MAX) as u32, c.to_vec()));
        }
    }
    parts
}

/// The bitstream stand-in: 16 bytes of FF, the sync word a Xilinx
/// bitstream has near its start, then SHA-256 blocks of the file's name.
pub fn bitstream() -> Vec<u8> {
    let mut out = vec![0xff; 16];
    out.extend_from_slice(&[0xaa, 0x99, 0x55, 0x66]);
    out.extend_from_slice(&ezusb::standin(BITSTREAM.0, BITSTREAM.1 - 20));
    out
}

/// Ways the board can misbehave, as a real one can; none by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Faults {
    /// Requests to stall: every time (`None`) or the Nth.
    stall: Vec<(u8, Option<u32>)>,
    deaf: Vec<u8>,
    corrupt: bool,
    dead: bool,
    not_ready: bool,
    no_done: bool,
    unlocked: bool,
    busy: bool,
    no_end: bool,
    pib: u32,
    lost: u64,
    thrown: bool,
    overflow: Option<u64>,
    stall_in: bool,
}

fn flag(k: &str, v: &str) -> Result<bool> {
    match v {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(Error::Invalid(format!("{k}={v}: 0 or 1"))),
    }
}

fn number<T: std::str::FromStr>(k: &str, v: &str) -> Result<T> {
    v.parse().map_err(|_| Error::Invalid(format!("{k}={v}: a number")))
}

fn hex_byte(k: &str, v: &str) -> Result<u8> {
    u8::from_str_radix(v, 16).map_err(|_| Error::Invalid(format!("{k}={v}: a byte in hexadecimal")))
}

impl Faults {
    /// Takes the option `k=v` when it is a fault; false when `k` is no
    /// fault option.
    fn parse(&mut self, k: &str, v: &str) -> Result<bool> {
        match k {
            "stall" => {
                for item in v.split(',').filter(|s| !s.is_empty()) {
                    let (request, nth) = match item.split_once(':') {
                        Some((r, n)) => (r, Some(number::<u32>(k, n)?)),
                        None => (item, None),
                    };
                    self.stall.push((hex_byte(k, request)?, nth));
                }
            }
            "deaf" => {
                for item in v.split(',').filter(|s| !s.is_empty()) {
                    self.deaf.push(hex_byte(k, item)?);
                }
            }
            "corrupt" => self.corrupt = flag(k, v)?,
            "dead" => self.dead = flag(k, v)?,
            "not_ready" => self.not_ready = flag(k, v)?,
            "no_done" => self.no_done = flag(k, v)?,
            "unlocked" => self.unlocked = flag(k, v)?,
            "busy" => self.busy = flag(k, v)?,
            "no_end" => self.no_end = flag(k, v)?,
            "pib" => self.pib = number(k, v)?,
            "lost" => self.lost = number(k, v)?,
            "thrown" => self.thrown = flag(k, v)?,
            "overflow" => self.overflow = Some(number(k, v)?),
            "stall_in" => self.stall_in = flag(k, v)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// Firmware parts, bitstream chunks and sample transfers.
pub fn log_rules(_: &[(String, String)]) -> crate::txlog::Rules {
    crate::txlog::Rules::digest_above(crate::txlog::HASH_ABOVE)
}

/// A board from the `-o` options (see the module documentation).
///
/// # Errors
///
/// On an unknown option or value.
pub fn build(options: &[(String, String)]) -> Result<Box<dyn DeviceModel>> {
    let mut m = LogicBoole::new();
    let mut fpga = false;
    for (k, v) in options {
        if m.faults.parse(k, v)? {
            continue;
        }
        match k.as_str() {
            "flashed" => m.running = flag(k, v)?,
            "fpga" => fpga = flag(k, v)?,
            "design" => m.design = number(k, v)?,
            "fw" => m.fw_version = number(k, v)?,
            "mark" => m.mark = if v == "none" { None } else { Some(number(k, v)?) },
            "product" => m.product.clone_from(v),
            "serial" => m.serial = flag(k, v)?,
            "fastest" => m.fastest = number(k, v)?,
            "stages" => m.stages = number(k, v)?,
            "period" => m.period = number(k, v)?,
            "burst" => m.burst = number(k, v)?,
            "running" => {
                if flag(k, v)? {
                    m.flags |= FLAG_STREAM | FLAG_RUN;
                }
            }
            other => return Err(Error::Invalid(format!("{NAME} has no option {other}"))),
        }
    }
    if fpga {
        m.configure();
    }
    m.firmware = firmware_descriptors(m.fw_version, &m.product, m.serial);
    Ok(Box::new(m))
}

fn device(id: (u16, u16), release: u16, strings: [u8; 3]) -> Vec<u8> {
    DeviceDescriptor {
        usb: 0x0200,
        class: [0, 0, 0],
        max_packet0: 64,
        vendor: id.0,
        product: id.1,
        device: release,
        strings,
        configurations: 1,
    }
    .bytes()
}

/// The descriptors of the FX3's boot loader: no strings, no endpoints.
pub fn boot_descriptors() -> Descriptors {
    let body = descriptor::interface(0, 0, 0, [0xff, 0xff, 0xff], 0);
    Descriptors {
        speed: Speed::High,
        device: device(BOOT_ID, 0x0100, [0, 0, 0]),
        configs: vec![descriptor::configuration(1, 0, 0x80, 100, &body)],
        strings: Vec::new(),
    }
}

/// The descriptors of the board's firmware.
pub fn firmware_descriptors(fw_version: u16, product: &str, serial: bool) -> Descriptors {
    let mut body = descriptor::interface(0, 0, 1, [0xff, 0, 0], 0).to_vec();
    body.extend_from_slice(&descriptor::endpoint(0x81, crate::model::BULK, PACKET as u16, 0));
    let mut strings = vec!["Logic Boole".to_owned(), product.to_owned()];
    if serial {
        strings.push(SERIAL.to_owned());
    }
    Descriptors {
        speed: Speed::High,
        device: device(ID, 0x0300 | fw_version & 0xff, [1, 2, if serial { 3 } else { 0 }]),
        configs: vec![descriptor::configuration(1, 0, 0x80, 200, &body)],
        strings,
    }
}

/// The emulated board.
#[allow(clippy::struct_excessive_bools)]
pub struct LogicBoole {
    boot: Descriptors,
    firmware: Descriptors,
    /// The firmware runs; else the boot loader of the ROM.
    running: bool,
    renumerate: bool,
    /// What the boot loader was sent: address and data.
    parts: Vec<(u32, Vec<u8>)>,
    fw_version: u16,
    mark: Option<u8>,
    product: String,
    serial: bool,
    /// The design version the stand-in bitstream gives.
    design: u8,
    fastest: u8,
    stages: u8,
    period: u64,
    burst: u64,
    /// Bits 3 to 5 of the status' byte 7.
    flags: u8,
    /// The FPGA holds a design.
    configured: bool,
    /// A `B3` was taken and no `B5` yet: the bytes so far.
    load: Option<Vec<u8>>,
    cfg_bytes: u32,
    cfg_flags: u16,
    regs: [u8; 256],
    /// The stream's buffer size in KB and the number of buffers, as `C2`
    /// set them.
    buffer: (u8, u8),
    /// RUN rose in this stream.
    ran: bool,
    capture: Capture,
    /// Requests seen, for a fault's Nth.
    counts: [u32; 256],
    faults: Faults,
}

/// What one capture made and what is left of it.
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools)]
struct Capture {
    /// The words the FX3 holds and has not passed on.
    fx3: Vec<u8>,
    /// `C5` came: the part-filled buffer may go, and an empty packet
    /// ends the data.
    ending: bool,
    empty_packet: bool,
    /// The next sample of a capture with no limit, and where it began.
    next: u64,
    endless: bool,
    /// The capture waits for a trigger that the inputs do not bring.
    waiting: bool,
    keep: usize,
    triggered: bool,
    words_before: u16,
    samples: u64,
    words: u64,
    done: bool,
    overflow: bool,
}

/// One trigger stage of kind 0.
#[derive(Clone, Copy, Debug, Default)]
struct StageBits {
    mask: u16,
    value: u16,
    rise: u16,
    fall: u16,
}

impl StageBits {
    fn met(self, now: u16, before: Option<u16>) -> bool {
        if now & self.mask != self.value {
            return false;
        }
        if self.rise | self.fall == 0 {
            return true;
        }
        before.is_some_and(|b| (!b & now & self.rise) | (b & !now & self.fall) != 0)
    }
}

impl Default for LogicBoole {
    fn default() -> Self {
        Self::new()
    }
}

impl LogicBoole {
    /// A board as it is plugged in: the boot loader, an empty FPGA.
    pub fn new() -> LogicBoole {
        LogicBoole {
            boot: boot_descriptors(),
            firmware: firmware_descriptors(3, "Logic Boole 16", true),
            running: false,
            renumerate: false,
            parts: Vec::new(),
            fw_version: 3,
            mark: Some(1),
            product: "Logic Boole 16".into(),
            serial: true,
            design: 5,
            fastest: 200,
            stages: 4,
            period: 4,
            burst: 4096,
            flags: 0,
            configured: false,
            load: None,
            cfg_bytes: 0,
            cfg_flags: 0,
            regs: [0; 256],
            buffer: (0, 0),
            ran: false,
            capture: Capture::default(),
            counts: [0; 256],
            faults: Faults::default(),
        }
    }

    /// The FPGA takes the design: its registers as they are after a load.
    fn configure(&mut self) {
        self.configured = true;
        self.regs = [0; 256];
        self.regs[..4].copy_from_slice(&[0x4c, 0x42, 0x16, self.design]);
        // Both thresholds start at 2048.
        self.regs[0x0c..0x10].copy_from_slice(&[0x00, 0x08, 0x00, 0x08]);
        self.regs[0x2b] = 13;
        self.regs[0x2c] = self.fastest;
        self.regs[0x2d] = if self.design >= 4 { self.stages } else { 0 };
        self.capture = Capture::default();
    }

    fn sample(&self, t: u64) -> u16 {
        t.checked_div(self.period).unwrap_or(0) as u16
    }

    /// The words of samples `from..to`: a word ends where the inputs
    /// change, and after 65536 samples.
    fn words(&self, from: u64, to: u64, out: &mut Vec<u8>) -> u64 {
        let mut t = from;
        let mut count = 0;
        while t < to {
            let change = t.checked_div(self.period).map_or(u64::MAX, |run| (run + 1) * self.period);
            let end = change.min(to).min(t + 65536);
            out.extend_from_slice(&self.sample(t).to_le_bytes());
            out.extend_from_slice(&((end - t - 1) as u16).to_le_bytes());
            count += 1;
            t = end;
        }
        count
    }

    /// The registers of a running capture as a read finds them.
    fn live_regs(&self) -> [u8; 256] {
        let mut r = self.regs;
        let c = &self.capture;
        let mut st = 0;
        if !self.faults.unlocked {
            st |= ST_LOCKED;
        }
        if self.flags & FLAG_RUN != 0 {
            st |= ST_RUN;
        }
        if c.done {
            st |= ST_DONE;
        }
        if c.overflow {
            st |= ST_OVERFLOW;
        }
        if self.faults.busy {
            st |= 1 << 5;
        }
        r[0x05] = st;
        r[0x18..0x1d].copy_from_slice(&c.samples.to_le_bytes()[..5]);
        r[0x24..0x2a].copy_from_slice(&(c.words + self.faults.lost).to_le_bytes()[..6]);
        r[0x2a] = u8::from(self.faults.thrown);
        r[0x34] = if c.triggered { 3 } else { u8::from(c.waiting) << 3 };
        r[0x36..0x38].copy_from_slice(&c.words_before.to_le_bytes());
        r
    }

    fn status(&self) -> Vec<u8> {
        let mut s = vec![0u8; 64];
        s[..4].copy_from_slice(b"LBC2");
        s[4..6].copy_from_slice(&self.fw_version.to_le_bytes());
        s[6] = 2;
        s[7] = 0x07 | self.flags | if self.configured { FLAG_FPGA } else { 0 };
        if self.configured {
            // DONE is GPIO 27, INIT_B GPIO 45.
            s[27] |= 0x08;
            s[29] |= 0x20;
            let regs = self.live_regs();
            s[62] = regs[0x03];
            s[63] = regs[0x05];
        }
        s[32..36].copy_from_slice(&self.cfg_bytes.to_le_bytes());
        s[36..38].copy_from_slice(&self.cfg_flags.to_le_bytes());
        s[48..52].copy_from_slice(&self.faults.pib.to_le_bytes());
        s[56] = self.buffer.0;
        s[57] = self.buffer.1;
        s
    }

    /// RUN rises: the registers are taken and the capture begins.
    fn run(&mut self, v: &mut Violations) {
        let r = self.regs;
        let limit = u64::from_le_bytes([r[0x10], r[0x11], r[0x12], r[0x13], r[0x14], 0, 0, 0]);
        let used = usize::from(r[0x31]);
        let keep = usize::from(u16::from_le_bytes([r[0x32], r[0x33]]));
        if r[0x04] != 1 {
            v.report(format!("register 04 is {:#04x} as RUN rises; the driver sets run-length, 01", r[0x04]));
        }
        if r[0x30] != 0 {
            v.report(format!("a capture clock, register 30 {:#04x}; the driver uses none", r[0x30]));
        }
        if u16::from_le_bytes([r[0x20], r[0x21]]) != u16::from(self.buffer.0) * 256 {
            v.report("register 20 does not agree with the buffer size C2 set");
        }
        if used > usize::from(r[0x2d]) {
            v.report(format!("{used} trigger stages in use; the design has {}", r[0x2d]));
        }
        if r[0x80..0x90].iter().any(|b| *b != 0) || r[0x2e] | r[0x2f] != 0 {
            v.report("a glitch filter or a Raspberry Pi line is on; the driver writes zeros");
        }
        if keep > 8184 {
            v.report(format!("{keep} words to keep; the FIFO keeps 8184"));
        }
        let mut stages = Vec::new();
        for i in 0..used.min(4) {
            if r[0x38 + i] != 0 {
                v.report(format!("stage {i} has mode {:#04x}; the driver writes kind 0", r[0x38 + i]));
            }
            let s = &r[0x40 + 16 * i..0x50 + 16 * i];
            if s[8..].iter().any(|b| *b != 0) {
                v.report(format!("stage {i} has lengths; the driver writes 0"));
            }
            let w = |k: usize| u16::from_le_bytes([s[k], s[k + 1]]);
            stages.push(StageBits { mask: w(0), value: w(2), rise: w(4), fall: w(6) });
        }
        let mut c = Capture { keep, ..Capture::default() };
        let mut start = 0;
        if !stages.is_empty() {
            // The stages are met one after the other, each by a later
            // sample than the one before it.
            let mut at = 0;
            let mut found = None;
            for t in 0..HORIZON {
                let before = (t > 0).then(|| self.sample(t - 1));
                if stages[at].met(self.sample(t), before) {
                    at += 1;
                    if at == stages.len() {
                        found = Some(t);
                        break;
                    }
                }
            }
            let Some(t) = found else {
                c.waiting = true;
                self.capture = c;
                return;
            };
            // The FIFO kept the newest words of before the trigger.
            let mut before = Vec::new();
            self.words(0, t, &mut before);
            let kept = before.len().saturating_sub(keep * 4);
            c.fx3.extend_from_slice(&before[kept..]);
            c.words_before = ((before.len() - kept) / 4) as u16;
            c.words = u64::from(c.words_before);
            c.triggered = true;
            start = t;
        }
        if limit == 0 {
            c.endless = true;
            c.next = start;
        } else {
            let mut end = start + limit;
            if let Some(n) = self.faults.overflow {
                // Sampling stops where word N would have gone.
                let per_word = if self.period == 0 { 65536 } else { self.period };
                let cut = start / per_word * per_word + n * per_word;
                if cut < end {
                    end = cut.max(start);
                    c.overflow = true;
                }
            }
            if (end - start) / self.period.max(1) > WORDS_MAX {
                v.report(format!("a capture of {limit} samples is more words than the model makes"));
                end = start + WORDS_MAX;
            }
            c.words += self.words(start, end, &mut c.fx3);
            c.samples = end - start;
            c.done = true;
        }
        self.capture = c;
    }

    /// A status poll of a capture with no limit: more words.
    fn more(&mut self) {
        if !self.capture.endless || self.flags & FLAG_RUN == 0 {
            return;
        }
        let from = self.capture.next;
        let to = from + self.burst * if self.period == 0 { 65536 } else { self.period };
        let mut out = Vec::new();
        let n = self.words(from, to, &mut out);
        let c = &mut self.capture;
        c.fx3.extend_from_slice(&out);
        c.words += n;
        c.samples += to - from;
        c.next = to;
    }

    /// RUN falls: sampling ends, and a capture that waited gives the
    /// words its FIFO kept.
    fn halt(&mut self) {
        self.flags &= !FLAG_RUN;
        if self.capture.waiting {
            let mut before = Vec::new();
            self.words(HORIZON.saturating_sub(self.capture.keep as u64 * 65536), HORIZON, &mut before);
            let kept = before.len().saturating_sub(self.capture.keep * 4);
            let c = &mut self.capture;
            c.words = ((before.len() - kept) / 4) as u64;
            c.fx3.extend_from_slice(&before[kept..]);
            c.waiting = false;
        }
        if self.capture.endless {
            self.capture.endless = false;
            self.capture.done = true;
        }
    }

    fn boot_control(&mut self, setup: Setup, data: &[u8], v: &mut Violations) -> Reply {
        if setup.kind() != VENDOR || setup.request != 0xa0 {
            v.report(format!(
                "request {:#04x} {:#04x} to the FX3's boot loader; only A0 is the driver's",
                setup.request_type, setup.request
            ));
            return Reply::Stall;
        }
        let address = u32::from(setup.value) | u32::from(setup.index) << 16;
        if setup.is_in() {
            let len = usize::from(setup.length);
            let Some((_, part)) =
                self.parts.iter().rev().find(|(a, d)| *a == address && d.len() >= len)
            else {
                v.report(format!("boot loader read of {len} bytes at {address:#010x}, which were not written"));
                return Reply::Stall;
            };
            let mut back = part[..len].to_vec();
            if self.faults.corrupt
                && let Some(b) = back.first_mut()
            {
                *b ^= 1;
            }
            return Reply::Data(back);
        }
        if data.len() > PART_MAX {
            v.report(format!("boot loader write of {} bytes; at most {PART_MAX}", data.len()));
        }
        if !data.is_empty() {
            self.parts.push((address, data.to_vec()));
            return Reply::ack();
        }
        // The jump: the upload must be the stand-in's parts, in order,
        // and the address its entry.
        let got = std::mem::take(&mut self.parts);
        if got != fx3_parts() || address != FIRMWARE_BASE.0 {
            let layout: Vec<(u32, usize)> = got.iter().map(|(a, d)| (*a, d.len())).collect();
            v.report(format!(
                "FX3 started at {address:#010x} after the parts (address, length) {layout:x?}, \
                 which are not the stand-in {}",
                FIRMWARE.0
            ));
            return Reply::ack();
        }
        if !self.faults.dead {
            self.running = true;
            self.renumerate = true;
        }
        Reply::ack()
    }

    fn write_regs(&mut self, at: usize, data: &[u8], v: &mut Violations) {
        if self.flags & FLAG_RUN != 0 {
            v.report(format!("registers from {at:#04x} written while RUN is high"));
        }
        for (i, b) in data.iter().enumerate() {
            let reg = at + i;
            let writable = matches!(reg,
                0x04 | 0x08..=0x0a | 0x0c..=0x14 | 0x20 | 0x21 | 0x2e..=0x33 | 0x38..=0x3b | 0x40..=0x8f);
            if !writable {
                v.report(format!("write of register {reg:#04x}, which is read only or not there"));
                continue;
            }
            if !self.faults.deaf.contains(&(reg as u8)) {
                self.regs[reg] = *b;
            }
        }
        // A duty cycle has 12 bits.
        self.regs[0x0d] &= 0x0f;
        self.regs[0x0f] &= 0x0f;
    }

    #[allow(clippy::too_many_lines)]
    fn firmware_control(&mut self, setup: Setup, data: &[u8], v: &mut Violations) -> Reply {
        if setup.kind() != VENDOR {
            v.report(format!("request {:#04x} {:#04x}; the board has vendor requests only",
                setup.request_type, setup.request));
            return Reply::Stall;
        }
        let n = &mut self.counts[usize::from(setup.request)];
        *n += 1;
        let nth = *n;
        if self.faults.stall.iter().any(|(r, k)| *r == setup.request && k.is_none_or(|k| k == nth)) {
            return Reply::Stall;
        }
        let len = usize::from(setup.length);
        let wrong = |v: &mut Violations, what: &str| {
            v.report(format!("request {:#04x}: {what}", setup.request));
            Reply::Stall
        };
        match (setup.request, setup.is_in()) {
            (0xb0, true) => {
                if len != 64 {
                    return wrong(v, "the status is 64 bytes");
                }
                self.more();
                Reply::Data(self.status())
            }
            (0xbb, true) => match self.mark.filter(|_| self.fw_version >= 3) {
                Some(mark) => Reply::Data(vec![mark, 0, 0, 0]),
                None => Reply::Stall,
            },
            (0xb3, false) => {
                self.flags &= !(FLAG_STREAM | FLAG_RUN);
                self.configured = false;
                self.cfg_bytes = 0;
                self.cfg_flags = CFG_INIT_LOW | CFG_DONE_LOW;
                if self.faults.not_ready {
                    self.load = None;
                } else {
                    self.cfg_flags |= CFG_READY;
                    self.load = Some(Vec::new());
                }
                Reply::ack()
            }
            (0xb4, false) => {
                if data.is_empty() || data.len() > PART_MAX {
                    return wrong(v, "bitstream data is 1 to 4096 bytes");
                }
                let Some(load) = self.load.as_mut() else {
                    return wrong(v, "bitstream data with no B3 taken");
                };
                load.extend_from_slice(data);
                self.cfg_bytes = load.len() as u32;
                Reply::ack()
            }
            (0xb5, false) => {
                let Some(load) = self.load.take() else {
                    return wrong(v, "the end of a load with no B3 taken");
                };
                self.cfg_flags |= CFG_ENDED;
                if load != bitstream() {
                    self.cfg_flags |= CFG_CRC;
                } else if !self.faults.no_done {
                    self.cfg_flags |= CFG_DONE;
                    self.configure();
                }
                Reply::ack()
            }
            (0xc0, false) => {
                self.flags |= FLAG_STARTED;
                Reply::ack()
            }
            (0xc2, false) => {
                if !self.configured {
                    return Reply::Stall;
                }
                if !(1..=63).contains(&setup.value) || setup.index == 0 || setup.index > 255 {
                    return wrong(v, "the buffers are 1 to 63 KB, and at least one");
                }
                self.buffer = (setup.value as u8, setup.index as u8);
                self.flags = self.flags & !FLAG_RUN | FLAG_STARTED | FLAG_STREAM;
                self.ran = false;
                self.capture = Capture::default();
                Reply::ack()
            }
            (0xc3, false) => {
                self.halt();
                self.flags &= !FLAG_STREAM;
                self.capture.fx3.clear();
                self.capture.ending = false;
                self.capture.empty_packet = false;
                Reply::ack()
            }
            (0xc4, false) => {
                if setup.value & 1 == 0 {
                    self.halt();
                    return Reply::ack();
                }
                if self.flags & FLAG_STREAM == 0 {
                    return wrong(v, "RUN high with no stream started");
                }
                if self.ran {
                    if self.flags & FLAG_RUN != 0 {
                        return Reply::ack();
                    }
                    return wrong(v, "RUN raised again in one stream");
                }
                self.ran = true;
                self.flags |= FLAG_RUN;
                self.run(v);
                Reply::ack()
            }
            (0xc5, false) => {
                if self.flags & FLAG_RUN != 0 {
                    return wrong(v, "the end of the data while RUN is high");
                }
                if !self.faults.no_end {
                    self.capture.ending = true;
                    self.capture.empty_packet = true;
                }
                Reply::ack()
            }
            (0xd0, false) => {
                let at = usize::from(setup.value);
                if data.is_empty() || data.len() > 64 || at + data.len() > 256 {
                    return wrong(v, "a register write is 1 to 64 bytes within the 256 registers");
                }
                if !self.configured {
                    return Reply::Stall;
                }
                self.write_regs(at, data, v);
                Reply::ack()
            }
            (0xd1, true) => {
                let at = usize::from(setup.value);
                if len == 0 || len > 64 || at + len > 256 {
                    return wrong(v, "a register read is 1 to 64 bytes within the 256 registers");
                }
                if !self.configured {
                    return Reply::Stall;
                }
                Reply::Data(self.live_regs()[at..at + len].to_vec())
            }
            _ => wrong(v, "not a request the driver sends to the firmware"),
        }
    }

    fn stream_in(&mut self, max: usize, v: &mut Violations) -> Reply {
        let reply = self.stream_data(max, v);
        if matches!(reply, Reply::Data(_)) && std::mem::take(&mut self.faults.stall_in) {
            return Reply::Stall;
        }
        reply
    }

    fn stream_data(&mut self, max: usize, v: &mut Violations) -> Reply {
        let buffer = usize::from(self.buffer.0) * 1024;
        if self.flags & FLAG_STREAM == 0 || buffer == 0 {
            // A read queued before the stream, or left after its stop.
            return Reply::Nak;
        }
        if !max.is_multiple_of(buffer) {
            v.report(format!("a read of {max} bytes; the driver reads whole buffers of {buffer}"));
        }
        let c = &mut self.capture;
        if c.ending {
            if !c.fx3.is_empty() {
                let n = c.fx3.len().min(max);
                let data: Vec<u8> = c.fx3.drain(..n).collect();
                // On a full packet, the empty one ends this read.
                if n < max && n.is_multiple_of(PACKET) {
                    c.empty_packet = false;
                }
                return Reply::Data(data);
            }
            if std::mem::take(&mut c.empty_packet) {
                return Reply::Data(Vec::new());
            }
            return Reply::Nak;
        }
        // Full buffers only, and a read ends when it is full.
        if c.fx3.len() / buffer * buffer >= max {
            return Reply::Data(c.fx3.drain(..max).collect());
        }
        Reply::Nak
    }
}

impl DeviceModel for LogicBoole {
    fn name(&self) -> &'static str {
        NAME
    }

    fn descriptors(&self) -> &Descriptors {
        if self.running { &self.firmware } else { &self.boot }
    }

    fn control(&mut self, setup: Setup, data: &[u8], v: &mut Violations) -> Reply {
        if self.running {
            self.firmware_control(setup, data, v)
        } else {
            self.boot_control(setup, data, v)
        }
    }

    fn out(&mut self, ep: u8, _data: &[u8], v: &mut Violations) -> Reply {
        v.report(format!("OUT transfer to endpoint {ep}; the board has none"));
        Reply::Stall
    }

    fn in_transfer(&mut self, ep: u8, max: usize, v: &mut Violations) -> Reply {
        if !self.running || ep != 1 {
            v.report(format!("IN transfer from endpoint {ep}"));
            return Reply::Stall;
        }
        self.stream_in(max, v)
    }

    fn reset(&mut self) {
        // A new attach: the FX3 keeps its firmware and the FPGA its
        // design, as the board keeps power; what the boot loader was sent
        // of an upload that did not end is gone.
        self.parts.clear();
    }

    fn take_renumeration(&mut self) -> bool {
        std::mem::take(&mut self.renumerate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::Device;

    const SET_CONFIG: Setup = Setup { request_type: 0, request: 9, value: 1, index: 0, length: 0 };

    fn opts(o: &[(&str, &str)]) -> Vec<(String, String)> {
        o.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    fn board(o: &[(&str, &str)]) -> Device {
        let mut dev = Device::new(build(&opts(o)).unwrap());
        dev.control(SET_CONFIG, &[], &mut Violations::default());
        dev
    }

    fn out(dev: &mut Device, request: u8, value: u16, index: u16, data: &[u8], v: &mut Violations) -> Reply {
        let setup = Setup { request_type: 0x40, request, value, index, length: data.len() as u16 };
        dev.control(setup, data, v)
    }

    fn input(dev: &mut Device, request: u8, value: u16, index: u16, len: u16, v: &mut Violations) -> Reply {
        dev.control(Setup { request_type: 0xc0, request, value, index, length: len }, &[], v)
    }

    fn data(r: Reply) -> Vec<u8> {
        match r {
            Reply::Data(d) => d,
            other => panic!("{other:?}"),
        }
    }

    fn status(dev: &mut Device, v: &mut Violations) -> Vec<u8> {
        data(input(dev, 0xb0, 0, 0, 64, v))
    }

    fn regs(dev: &mut Device, at: u16, len: u16, v: &mut Violations) -> Vec<u8> {
        data(input(dev, 0xd1, at, 0, len, v))
    }

    /// The upload as the driver does it: each part written and read back,
    /// then the jump.
    fn upload(dev: &mut Device, v: &mut Violations) {
        for (address, part) in fx3_parts() {
            let (lo, hi) = (address as u16, (address >> 16) as u16);
            assert_eq!(out(dev, 0xa0, lo, hi, &part, v), Reply::ack());
            assert_eq!(data(input(dev, 0xa0, lo, hi, part.len() as u16, v)), part);
        }
        out(dev, 0xa0, FIRMWARE_BASE.0 as u16, (FIRMWARE_BASE.0 >> 16) as u16, &[], v);
    }

    /// The load as the driver does it.
    fn load(dev: &mut Device, bits: &[u8], v: &mut Violations) -> Vec<u8> {
        out(dev, 0xb3, 0, 0, &[], v);
        assert_eq!(status(dev, v)[36] & 4, 4, "ready");
        for chunk in bits.chunks(4096) {
            assert_eq!(out(dev, 0xb4, 0, 0, chunk, v), Reply::ack());
        }
        out(dev, 0xb5, 0, 0, &[], v);
        status(dev, v)
    }

    /// A capture's registers and the stream's start, as the driver's.
    fn arm(dev: &mut Device, limit: u64, stages: &[[u16; 4]], keep: u16, v: &mut Violations) {
        out(dev, 0xd0, 0x04, 0, &[1], v);
        out(dev, 0xd0, 0x08, 0, &[199, 0, 0], v);
        out(dev, 0xd0, 0x10, 0, &limit.to_le_bytes()[..5], v);
        out(dev, 0xd0, 0x20, 0, &[0, 0x10], v);
        let k = keep.to_le_bytes();
        out(dev, 0xd0, 0x30, 0, &[0, stages.len() as u8, k[0], k[1]], v);
        for (i, s) in stages.iter().enumerate() {
            let mut bytes = [0u8; 16];
            for (j, w) in s.iter().enumerate() {
                bytes[2 * j..2 * j + 2].copy_from_slice(&w.to_le_bytes());
            }
            out(dev, 0xd0, 0x38 + i as u16, 0, &[0], v);
            out(dev, 0xd0, 0x40 + 16 * i as u16, 0, &bytes, v);
        }
        out(dev, 0xd0, 0x80, 0, &[0; 16], v);
        out(dev, 0xd0, 0x2e, 0, &[0; 2], v);
        out(dev, 0xc0, 0, 0, &[], v);
        out(dev, 0xc3, 0, 0, &[], v);
        assert_eq!(out(dev, 0xc2, 16, 8, &[], v), Reply::ack());
    }

    /// The samples a stream's words hold.
    fn samples(words: &[u8]) -> Vec<u16> {
        let mut out = Vec::new();
        for w in words.as_chunks::<4>().0 {
            let n = usize::from(u16::from_le_bytes([w[2], w[3]])) + 1;
            out.extend(std::iter::repeat_n(u16::from_le_bytes([w[0], w[1]]), n));
        }
        out
    }

    #[test]
    fn the_stand_ins_are_what_the_driver_checks_for() {
        let img = fx3_image();
        assert_eq!(&img[..4], b"CY\x1c\xb0");
        assert_eq!(img.len(), 4 + 8 + 10_000 + 8 + 256 + 8 + 4);
        let parts = fx3_parts();
        let layout: Vec<(u32, usize)> = parts.iter().map(|(a, d)| (*a, d.len())).collect();
        assert_eq!(
            layout,
            [(0x4000_3000, 4096), (0x4000_4000, 4096), (0x4000_5000, 1808), (0x100, 256)]
        );
        let bits = bitstream();
        assert_eq!(bits.len(), 20_000);
        assert_eq!(bits[16..20], [0xaa, 0x99, 0x55, 0x66]);
    }

    /// The files `lb16_standin` of `tools/emu/logic-boole-16.sh` writes:
    /// the script and the model make the same bytes.
    #[test]
    fn the_stand_ins_are_the_scenarios() {
        use sha2::{Digest as _, Sha256};
        let sum = |d: &[u8]| crate::txlog::hex(&Sha256::digest(d));
        assert_eq!(
            sum(&fx3_image()),
            "0dc19ca81d7e44ac43b7021491e195367e756d18e2c208764b030dd4974bbb6e"
        );
        assert_eq!(
            sum(&bitstream()),
            "f7c72f05bc15f0625446276a68840e5952200db2e50987d8adcafd553b8fd787"
        );
    }

    #[test]
    fn the_upload_brings_the_firmwares_device() {
        let mut v = Violations::default();
        let mut dev = board(&[]);
        assert_eq!(dev.descriptors().device[8..12], [0xb4, 0x04, 0xf3, 0x00]);
        upload(&mut dev, &mut v);
        assert!(dev.take_renumeration());
        assert!(!dev.take_renumeration());
        assert_eq!(dev.model_descriptors().device[8..12], [0xb4, 0x04, 0xf1, 0x00]);
        assert_eq!(dev.model_descriptors().strings, ["Logic Boole", "Logic Boole 16", SERIAL]);
        assert!(v.is_empty(), "{:?}", v.drain());
    }

    #[test]
    fn flags_an_upload_that_is_not_the_stand_in() {
        let mut v = Violations::default();
        let mut dev = board(&[]);
        let parts = fx3_parts();
        out(&mut dev, 0xa0, 0x3000, 0x4000, &parts[0].1, &mut v);
        out(&mut dev, 0xa0, 0x3000, 0x4000, &[], &mut v);
        assert_eq!(v.drain().len(), 1, "a jump after one part of four");
        assert!(!dev.take_renumeration());
        // Another entry than the image's.
        for (address, part) in fx3_parts() {
            out(&mut dev, 0xa0, address as u16, (address >> 16) as u16, &part, &mut v);
        }
        out(&mut dev, 0xa0, 0x3004, 0x4000, &[], &mut v);
        assert_eq!(v.drain().len(), 1, "a jump past the entry");
        assert_eq!(input(&mut dev, 0xa0, 0x3000, 0x4000, 16, &mut v), Reply::Stall);
        assert_eq!(v.drain().len(), 1, "a read of what was not written");
        assert_eq!(out(&mut dev, 0xa0, 0x3000, 0x4000, &[0; 4097], &mut v), Reply::ack());
        assert_eq!(v.drain().len(), 1, "a part over 4096 bytes");
        assert_eq!(input(&mut dev, 0xb0, 0, 0, 64, &mut v), Reply::Stall);
        assert_eq!(v.drain().len(), 1, "the status asked of the boot loader");
    }

    #[test]
    fn the_boot_loaders_faults() {
        let mut v = Violations::default();
        let mut dev = board(&[("corrupt", "1")]);
        let (address, part) = fx3_parts().remove(0);
        out(&mut dev, 0xa0, address as u16, (address >> 16) as u16, &part, &mut v);
        let back = data(input(&mut dev, 0xa0, address as u16, (address >> 16) as u16, 4096, &mut v));
        assert_ne!(back, part);
        let mut dev = board(&[("dead", "1")]);
        upload(&mut dev, &mut v);
        assert!(!dev.take_renumeration());
        assert!(v.is_empty());
    }

    #[test]
    fn the_status_and_the_mark() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1")]);
        let s = status(&mut dev, &mut v);
        assert_eq!(&s[..4], b"LBC2");
        assert_eq!((s[4], s[6], s[7]), (3, 2, 0x07));
        assert_eq!(s[27] & 0x08, 0, "DONE with no design");
        assert_eq!(data(input(&mut dev, 0xbb, 0, 0, 4, &mut v)), [1, 0, 0, 0]);
        // No registers answer before the load.
        assert_eq!(input(&mut dev, 0xd1, 0, 0, 64, &mut v), Reply::Stall);
        assert!(v.is_empty());
        for o in [[("mark", "none")], [("fw", "2")]] {
            let mut dev = board(&[("flashed", "1"), o[0]]);
            assert_eq!(input(&mut dev, 0xbb, 0, 0, 4, &mut v), Reply::Stall);
        }
        let mut dev = board(&[("flashed", "1"), ("fpga", "1"), ("running", "1")]);
        let s = status(&mut dev, &mut v);
        assert_eq!(s[7], 0x77);
        assert_eq!((s[27] & 0x08, s[62], s[63]), (0x08, 5, ST_LOCKED | ST_RUN));
        assert!(v.is_empty());
    }

    #[test]
    fn the_fpga_takes_the_stand_in_and_refuses_another_file() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1")]);
        let s = load(&mut dev, &bitstream(), &mut v);
        assert_eq!(u32::from_le_bytes(s[32..36].try_into().unwrap()), 20_000);
        assert_eq!(s[36], (CFG_INIT_LOW | CFG_DONE_LOW | CFG_READY | CFG_DONE | CFG_ENDED) as u8);
        assert_eq!(s[27] & 0x08, 0x08);
        let r = regs(&mut dev, 0, 64, &mut v);
        assert_eq!(r[..6], [0x4c, 0x42, 0x16, 5, 0, ST_LOCKED]);
        assert_eq!(r[0x0c..0x10], [0, 8, 0, 8]);
        assert_eq!((r[0x2b], r[0x2c], r[0x2d]), (13, 200, 4));
        // Another file with the sync word: a CRC error, and no design.
        let mut other = bitstream();
        other[5000] ^= 1;
        let s = load(&mut dev, &other, &mut v);
        assert_eq!(s[36] & (CFG_CRC | CFG_DONE) as u8, CFG_CRC as u8);
        assert_eq!(s[27] & 0x08, 0);
        assert!(v.is_empty(), "{:?}", v.drain());
        // Data and an end with no begin.
        assert_eq!(out(&mut dev, 0xb4, 0, 0, &[0; 16], &mut v), Reply::Stall);
        assert_eq!(out(&mut dev, 0xb5, 0, 0, &[], &mut v), Reply::Stall);
        assert_eq!(v.drain().len(), 2);
    }

    #[test]
    fn the_loads_faults() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1"), ("not_ready", "1")]);
        out(&mut dev, 0xb3, 0, 0, &[], &mut v);
        assert_eq!(status(&mut dev, &mut v)[36] & CFG_READY as u8, 0);
        let mut dev = board(&[("flashed", "1"), ("no_done", "1")]);
        let s = load(&mut dev, &bitstream(), &mut v);
        assert_eq!((s[36] & CFG_DONE as u8, s[27] & 0x08), (0, 0));
        let mut dev = board(&[("flashed", "1"), ("unlocked", "1")]);
        load(&mut dev, &bitstream(), &mut v);
        assert_eq!(regs(&mut dev, 5, 1, &mut v), [0]);
        let mut dev = board(&[("flashed", "1"), ("design", "3")]);
        load(&mut dev, &bitstream(), &mut v);
        assert_eq!(regs(&mut dev, 0x2d, 1, &mut v), [0], "design 3 has no trigger");
        let mut dev = board(&[("flashed", "1"), ("stall", "b4:2")]);
        out(&mut dev, 0xb3, 0, 0, &[], &mut v);
        assert_eq!(out(&mut dev, 0xb4, 0, 0, &[1; 8], &mut v), Reply::ack());
        assert_eq!(out(&mut dev, 0xb4, 0, 0, &[1; 8], &mut v), Reply::Stall);
        assert_eq!(out(&mut dev, 0xb4, 0, 0, &[1; 8], &mut v), Reply::ack());
        assert!(v.is_empty());
    }

    #[test]
    fn registers_keep_what_is_written_where_they_can() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1"), ("fpga", "1"), ("deaf", "0e")]);
        out(&mut dev, 0xd0, 0x0c, 0, &[0x35, 0x04, 0x35, 0x04], &mut v);
        // Pod B's low byte is deaf: it keeps 00.
        assert_eq!(regs(&mut dev, 0x0c, 4, &mut v), [0x35, 0x04, 0x00, 0x04]);
        assert!(v.is_empty());
        out(&mut dev, 0xd0, 0x05, 0, &[1], &mut v);
        assert_eq!(v.drain().len(), 1, "a write of the status register");
        assert_eq!(out(&mut dev, 0xd0, 0xf0, 0, &[0; 32], &mut v), Reply::Stall);
        assert_eq!(input(&mut dev, 0xd1, 0, 0, 65, &mut v), Reply::Stall);
        assert_eq!(input(&mut dev, 0xb8, 0, 0, 258, &mut v), Reply::Stall);
        assert_eq!(out(&mut dev, 0xc1, 0, 0, &[], &mut v), Reply::Stall);
        assert_eq!(v.drain().len(), 4);
    }

    #[test]
    fn a_capture_with_a_limit_is_whole_at_once() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1"), ("fpga", "1")]);
        arm(&mut dev, 10, &[], 0, &mut v);
        // Nothing before RUN, and less than a buffer after it.
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Nak);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Nak);
        let s = status(&mut dev, &mut v);
        assert_eq!((s[7] & FLAG_RUN, s[63] & ST_DONE), (FLAG_RUN, ST_DONE));
        out(&mut dev, 0xc4, 0, 0, &[], &mut v);
        out(&mut dev, 0xc5, 0, 0, &[], &mut v);
        // The part-filled buffer, then the empty packet in the next read.
        let words = data(dev.transfer_in(1, 16384, &mut v));
        assert_eq!(samples(&words), [0, 0, 0, 0, 1, 1, 1, 1, 2, 2]);
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Data(Vec::new()));
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Nak);
        out(&mut dev, 0xc3, 0, 0, &[], &mut v);
        let r = regs(&mut dev, 0, 64, &mut v);
        assert_eq!((r[0x18], r[0x24]), (10, 3));
        assert!(v.is_empty(), "{:?}", v.drain());
    }

    #[test]
    fn full_buffers_pass_and_a_full_packet_takes_the_empty_one() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1"), ("fpga", "1")]);
        // 4096 + 128 words: one buffer, and a quarter of a packet's worth
        // of four packets.
        arm(&mut dev, 4 * (4096 + 512), &[], 0, &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        // A read of two buffers waits; one of one buffer is filled.
        assert_eq!(dev.transfer_in(1, 32768, &mut v), Reply::Nak);
        assert_eq!(data(dev.transfer_in(1, 16384, &mut v)).len(), 16384);
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Nak);
        out(&mut dev, 0xc4, 0, 0, &[], &mut v);
        out(&mut dev, 0xc5, 0, 0, &[], &mut v);
        // 2048 bytes end on a full packet: the empty one ends this read.
        assert_eq!(data(dev.transfer_in(1, 16384, &mut v)).len(), 2048);
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Nak);
        assert!(v.is_empty(), "{:?}", v.drain());
    }

    #[test]
    fn a_trigger_keeps_the_newest_words_and_begins_a_word() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1"), ("fpga", "1")]);
        // A1 rising with A0 low: the counter goes 1 to 2 at sample 8.
        arm(&mut dev, 6, &[[1, 0, 2, 0]], 1, &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        let r = regs(&mut dev, 0x18, 0x20, &mut v);
        assert_eq!((r[0x34 - 0x18], r[0x36 - 0x18]), (3, 1));
        assert_eq!(r[0], 6, "samples from the trigger on");
        out(&mut dev, 0xc4, 0, 0, &[], &mut v);
        out(&mut dev, 0xc5, 0, 0, &[], &mut v);
        let words = data(dev.transfer_in(1, 16384, &mut v));
        // One word kept of the two before, then six samples from 8.
        assert_eq!(samples(&words), [1, 1, 1, 1, 2, 2, 2, 2, 3, 3]);
        assert_eq!(words.len(), 12);
        // Two stages: A0 high, then a later sample with A1 high.
        arm(&mut dev, 2, &[[1, 1, 0, 0], [2, 2, 0, 0]], 8184, &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        out(&mut dev, 0xc4, 0, 0, &[], &mut v);
        out(&mut dev, 0xc5, 0, 0, &[], &mut v);
        let words = data(dev.transfer_in(1, 16384, &mut v));
        assert_eq!(samples(&words), [0, 0, 0, 0, 1, 1, 1, 1, 2, 2]);
        assert!(v.is_empty(), "{:?}", v.drain());
    }

    #[test]
    fn a_trigger_that_does_not_come_waits_until_run_falls() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1"), ("fpga", "1"), ("period", "0")]);
        arm(&mut dev, 100, &[[1, 1, 0, 0]], 2, &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        let s = status(&mut dev, &mut v);
        assert_eq!(s[63] & ST_DONE, 0);
        assert_eq!(regs(&mut dev, 0x34, 1, &mut v), [8], "waiting");
        out(&mut dev, 0xc4, 0, 0, &[], &mut v);
        out(&mut dev, 0xc5, 0, 0, &[], &mut v);
        // The two words the FIFO kept, of quiet inputs.
        let words = data(dev.transfer_in(1, 16384, &mut v));
        assert_eq!(words, [0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff]);
        assert_eq!(regs(&mut dev, 0x34, 1, &mut v), [0]);
        assert!(v.is_empty(), "{:?}", v.drain());
    }

    #[test]
    fn a_capture_with_no_limit_grows_at_each_poll() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1"), ("fpga", "1"), ("burst", "4096")]);
        arm(&mut dev, 0, &[], 0, &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Nak);
        assert_eq!(status(&mut dev, &mut v)[63] & ST_DONE, 0);
        let first = data(dev.transfer_in(1, 16384, &mut v));
        assert_eq!(samples(&first)[..5], [0, 0, 0, 0, 1]);
        status(&mut dev, &mut v);
        let second = data(dev.transfer_in(1, 16384, &mut v));
        assert_eq!(second[..4], [0x00, 0x10, 3, 0]);
        out(&mut dev, 0xc4, 0, 0, &[], &mut v);
        assert_eq!(status(&mut dev, &mut v)[63] & ST_DONE, ST_DONE);
        assert!(v.is_empty(), "{:?}", v.drain());
    }

    #[test]
    fn flags_a_capture_outside_the_drivers_rules() {
        let mut v = Violations::default();
        let mut dev = board(&[("flashed", "1"), ("fpga", "1")]);
        assert_eq!(out(&mut dev, 0xc4, 1, 0, &[], &mut v), Reply::Stall);
        assert_eq!(v.drain().len(), 1, "RUN with no stream");
        arm(&mut dev, 10, &[], 0, &mut v);
        out(&mut dev, 0xd0, 0x04, 0, &[0], &mut v);
        out(&mut dev, 0xd0, 0x20, 0, &[0, 0x20], &mut v);
        out(&mut dev, 0xd0, 0x80, 0, &[3], &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        assert_eq!(v.drain().len(), 3, "raw format, another buffer size, a glitch filter");
        assert_eq!(out(&mut dev, 0xc5, 0, 0, &[], &mut v), Reply::Stall);
        out(&mut dev, 0xd0, 0x04, 0, &[1], &mut v);
        assert_eq!(v.drain().len(), 2, "the end and a register while RUN is high");
        out(&mut dev, 0xc4, 0, 0, &[], &mut v);
        assert_eq!(out(&mut dev, 0xc4, 1, 0, &[], &mut v), Reply::Stall);
        assert_eq!(v.drain().len(), 1, "RUN raised again in one stream");
        dev.transfer_in(1, 1000, &mut v);
        assert_eq!(v.drain().len(), 1, "a read that is no whole buffer");
        assert_eq!(out(&mut dev, 0xc2, 64, 8, &[], &mut v), Reply::Stall);
        assert_eq!(v.drain().len(), 1, "a buffer of 64 KB");
    }

    #[test]
    fn the_captures_faults() {
        let mut v = Violations::default();
        let o = [("flashed", "1"), ("fpga", "1")];
        let with = |extra: (&'static str, &'static str)| board(&[o[0], o[1], extra]);
        let mut dev = with(("no_end", "1"));
        arm(&mut dev, 10, &[], 0, &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        out(&mut dev, 0xc4, 0, 0, &[], &mut v);
        out(&mut dev, 0xc5, 0, 0, &[], &mut v);
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Nak);
        let mut dev = with(("stall_in", "1"));
        arm(&mut dev, 10, &[], 0, &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Nak);
        out(&mut dev, 0xc4, 0, 0, &[], &mut v);
        out(&mut dev, 0xc5, 0, 0, &[], &mut v);
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Stall);
        assert_eq!(dev.transfer_in(1, 16384, &mut v), Reply::Data(Vec::new()));
        let mut dev = with(("overflow", "2"));
        arm(&mut dev, 100, &[], 0, &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        let r = regs(&mut dev, 0, 64, &mut v);
        assert_eq!((r[5] & ST_OVERFLOW, r[0x18], r[0x24]), (ST_OVERFLOW, 8, 2));
        let mut dev = with(("lost", "3"));
        arm(&mut dev, 8, &[], 0, &mut v);
        out(&mut dev, 0xc4, 1, 0, &[], &mut v);
        assert_eq!(regs(&mut dev, 0x24, 1, &mut v), [5]);
        let mut dev = board(&[o[0], o[1], ("busy", "1"), ("thrown", "1"), ("pib", "7")]);
        assert_eq!(regs(&mut dev, 5, 1, &mut v)[0] >> 5, 1);
        assert_eq!(regs(&mut dev, 0x2a, 1, &mut v), [1]);
        assert_eq!(status(&mut dev, &mut v)[48], 7);
        assert!(v.is_empty(), "{:?}", v.drain());
    }

    #[test]
    fn options_are_checked() {
        for bad in [("flashed", "2"), ("stall", "zz"), ("mark", "x"), ("nothing", "1")] {
            assert!(build(&opts(&[bad])).is_err(), "{bad:?}");
        }
        let dev = board(&[("flashed", "1"), ("product", "FX3 Bulk Loop"), ("serial", "0")]);
        assert_eq!(dev.descriptors().strings, ["Logic Boole", "FX3 Bulk Loop"]);
    }
}
