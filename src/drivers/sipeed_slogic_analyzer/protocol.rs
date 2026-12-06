// Counterpart in sigrok:
//   libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic.c,
//   libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic.h,
//   libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic_data.c (the samples, the trigger, the report),
//   libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic_usb.c (the transfers),
//   libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic16u3.c,
//   libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic32u3.c,
//   Copyright (C) 2023-2025 Shenzhen Sipeed Technology Co., Ltd.,
//   with commits by taorye
//   (libsigrok 61cf6c96).
// This file is a port of the sigrok counterpart, GPL-3.0-or-later like it.

//! The wire protocol of the Sipeed `SLogic16` U3 and `SLogic32` U3, as the
//! vendor's libslogic core speaks it (`slogic/` of the driver in
//! `sipeed/libsigrok`, branch `slogic-dev`). The firmware is closed; what
//! follows is that code's view of it.
//!
//! **The device**: `359f:3031` (16U3) and `359f:3032` (32U3), interface 0,
//! one bulk IN endpoint, `0x82`, for the samples. Everything else is
//! vendor control transfers on registers of 32 bits, little endian: a
//! read is `c0 00`, a write `40 01`, `wValue` the address, `wIndex` 0, 4
//! bytes, 500 ms.
//!
//! | address | register | |
//! |---|---|---|
//! | `0004` | control | 0 stops, 1 runs, 2 resets |
//! | `000c` | mailbox | a command written, its header read |
//! | `0010`.. | payload | the command's words, up to four |
//!
//! **A mailbox command** (1 channels, 2 samplerate, 3 threshold, 5
//! pattern): write it, read the header until bit 16 says the payload is
//! there (8 reads at most), read the payload, whose length in bytes is
//! bits 9 to 15 of the header, write it back changed, read it again.
//!
//! - channels: the mask of the channels sampled, the low 4, 8, 16 or 32;
//! - samplerate: the first word holds the index of a clock base in its
//!   low half and that base in MHz in its high half, 0 where the index
//!   has none; writing the word selects the index it names. The second
//!   word is the divider less one. The 800 MHz base is taken where there
//!   is one, as the C does, and another only for a rate 800 MHz cannot
//!   make ([`Link::aux_rate`]);
//! - threshold: the DAC's count, `volts / 3.33 / 2 * 1024` rounded;
//! - pattern: 0 the inputs, 1 and 2 the analyzer's test patterns.
//!
//! **A capture**: stop, reset (2 then 0), the endpoint's halt cleared,
//! stop again, the four commands in the order above, the sample transfers
//! queued, run. The stream has no framing: a sample after another, bit 0
//! being D0, two samples a byte with 4 channels (the earlier in the low
//! half), a byte with 8, two and four bytes little endian with 16 and 32.
//! The 16U3 starts mid word, so the first 4 bytes of each run are dropped.
//! A stop ends it.
//!
//! **Transfers** hold about 5 ms of samples, in multiples of 32 KiB up to
//! 2 MiB, 16 of them in flight, fewer when the capture needs fewer: a
//! capture with a sample limit and no trigger asks for exactly the bytes
//! it needs ([`pick_size`], [`ring`]).
//!
//! **The link**: the rates the driver offers follow the speed the host
//! reports. Over USB 2 an analyzer is held to 320 MHz over the channel
//! count, a 32U3 over 5 Gbit/s to 3200 MHz over it ([`link_max_rate`]).

use super::LOG_TARGET;
use crate::core::{Error, TriggerMatch};
use crate::usb::{ControlRequest, Speed, Transport};
use std::time::Duration;

/// The vendor id of every analyzer.
pub const VENDOR_ID: u16 = 0x359f;
/// The interface the driver claims.
pub const INTERFACE: u8 = 0;
/// `REQ_REG_READ`.
pub const REQ_REG_READ: u8 = 0x00;
/// `REQ_REG_WRITE`.
pub const REQ_REG_WRITE: u8 = 0x01;
/// The control register.
pub const R_CTRL: u16 = 0x0004;
/// The mailbox: a command written, its header read.
pub const R_AUX: u16 = 0x000c;
/// The first word of the mailbox's payload.
pub const R_AUX_PAYLOAD: u16 = 0x0010;
/// Control value: stop.
pub const CTRL_STOP: u32 = 0;
/// Control value: run.
pub const CTRL_RUN: u32 = 1;
/// Control value: reset.
pub const CTRL_RST: u32 = 2;
/// Mailbox command: the channel mask.
pub const AUX_CMD_CHANNEL: u32 = 1;
/// Mailbox command: the clock base and the divider.
pub const AUX_CMD_RATE: u32 = 2;
/// Mailbox command: the threshold's DAC count.
pub const AUX_CMD_VREF: u32 = 3;
/// Mailbox command: the pattern mode.
pub const AUX_CMD_TEST: u32 = 5;
/// `CTRL_TIMEOUT_MS`.
pub const CTRL_TIMEOUT: Duration = Duration::from_millis(500);
/// `AUX_POLL_RETRIES`: header reads before a command is given up.
pub const AUX_POLL_RETRIES: usize = 8;
/// The clock base taken where the analyzer has it, in MHz.
pub const PREFERRED_BASE_MHZ: u16 = 800;
/// `SLOGIC_MAX_TRANSFERS`.
pub const MAX_TRANSFERS: usize = 16;
/// `MIN_IN_FLIGHT`: fewer, and the analyzer's buffer can overflow.
pub const MIN_IN_FLIGHT: usize = 4;
/// Transfers are multiples of this.
pub const ALIGN: u64 = 32 * 1024;
/// `XFER_MAX`.
pub const XFER_MAX: u64 = 2 * 1024 * 1024;
/// `XFER_TARGET_US`: the samples of this long go in a transfer.
pub const XFER_TARGET_US: u64 = 5000;
/// `TIMEOUT_FLOOR_MS`.
pub const TIMEOUT_FLOOR_MS: u64 = 50;
/// `STOP_TRIES`: stops tried at the end of a capture.
pub const STOP_TRIES: usize = 10;
/// `DRAIN_LOOPS`.
pub const DRAIN_LOOPS: usize = 32;
/// `DRAIN_CHUNK`.
pub const DRAIN_CHUNK: usize = 64 * 1024;
/// How long a run is given, at least, to bring its first samples before
/// the analyzer is armed again. The C driver arms it again once the last
/// transfer it queued has timed out, after 50 to 110 ms ([`xfer_timeout`]),
/// which a host that holds a transfer up for that long (a loaded machine,
/// the emulator's) takes for an analyzer that did not start.
pub const START_WAIT_FLOOR: Duration = Duration::from_millis(500);
/// `SLOGIC_STREAM_IDLE_US`: silence that ends a capture that had samples.
pub const STREAM_IDLE: Duration = Duration::from_secs(1);
/// Bytes in flight at most. On Linux 8 MiB: it gives all of a user's
/// programs 16 MB of transfers by default (`usbfs_memory_mb`); the C
/// driver asks for more and takes what it gets, which nusb's queue cannot.
/// Other systems have no such budget: 256 MiB there, which is the C
/// driver's 16 transfers for every size it picks, and holds a `transfer_size`
/// asked for to as many as fit, [`MIN_IN_FLIGHT`] at least.
pub const IN_FLIGHT_BYTES: u64 = if cfg!(target_os = "linux") { 8 << 20 } else { 256 << 20 };
/// The largest `transfer_size` taken.
pub const MAX_TRANSFER_SIZE: u64 = 128 << 20;
/// Bytes of transfers that may wait to be made into packets before the
/// capture fails for a consumer that cannot keep up. The C core's queue
/// has no bound in libsigrok and grows until the memory is gone.
pub const MAX_BACKLOG_BYTES: usize = if cfg!(test) { 8 << 20 } else { 512 << 20 };
/// The vendor's firmware update tool, which runs in a browser with `WebUSB`
/// and puts the analyzer into its update mode itself.
pub const UPDATE_TOOL_URL: &str = "https://slogic.sipeed.com/ota/index.html";
/// The pattern names, by their mode (`slogic_pattern_names[]`).
pub const PATTERNS: [&str; 3] = ["Normal", "USB connection test", "Emulation"];

const MHZ: u64 = 1_000_000;

/// One analyzer of the family (`slogic_model`).
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    /// The name in the driver's messages.
    pub name: &'static str,
    /// The name a scan shows.
    pub product: &'static str,
    /// The product id.
    pub product_id: u16,
    /// The sample endpoint.
    pub ep_in: u8,
    /// The channel count of each mode with its highest rate in Hz, the
    /// narrowest mode first.
    pub modes: &'static [(u32, u64)],
    /// The rates offered, ascending.
    pub rates: &'static [u64],
    /// Bytes dropped at the start of each run.
    pub first_drop: usize,
    /// The oldest firmware the driver is known to work with, as the
    /// serial number names it: its build time, `YYYYMMDDhhmm`.
    pub min_firmware: &'static str,
    /// Where the vendor keeps this analyzer's firmware files.
    pub firmware_url: &'static str,
}

/// `slogic_model_16u3`.
pub static SLOGIC16U3: Model = Model {
    name: "SLogic16U3",
    product: "SLogic16 U3",
    product_id: 0x3031,
    ep_in: 0x82,
    modes: &[(4, 800 * MHZ), (8, 400 * MHZ), (16, 200 * MHZ)],
    rates: &[
        5 * MHZ,
        8 * MHZ,
        10 * MHZ,
        16 * MHZ,
        20 * MHZ,
        25 * MHZ,
        32 * MHZ,
        40 * MHZ,
        50 * MHZ,
        80 * MHZ,
        100 * MHZ,
        160 * MHZ,
        200 * MHZ,
        400 * MHZ,
        800 * MHZ,
    ],
    // The firmware opens its gate mid word.
    first_drop: 4,
    // What the vendor's update tool installed on 2026-11-30, and what the
    // driver ran well on. The vendor's release notes of `SLogic` 2.3.3 name
    // 202610230648, 51 minutes younger; 202512191855 misses settings.
    min_firmware: "202610230557",
    firmware_url: "https://dl.sipeed.com/SLogic/SLogic16U3/4_Firmware/",
};

/// `slogic_model_32u3`.
pub static SLOGIC32U3: Model = Model {
    name: "SLogic32U3",
    product: "SLogic32 U3",
    product_id: 0x3032,
    ep_in: 0x82,
    modes: &[(4, 1400 * MHZ), (8, 800 * MHZ), (16, 400 * MHZ), (32, 200 * MHZ)],
    rates: &[
        5 * MHZ,
        8 * MHZ,
        10 * MHZ,
        16 * MHZ,
        20 * MHZ,
        25 * MHZ,
        32 * MHZ,
        40 * MHZ,
        50 * MHZ,
        80 * MHZ,
        100 * MHZ,
        160 * MHZ,
        200 * MHZ,
        400 * MHZ,
        800 * MHZ,
        1400 * MHZ,
    ],
    first_drop: 0,
    // The vendor's release notes of `SLogic` 2.3.3; no unit was at hand.
    min_firmware: "202610150528",
    firmware_url: "https://dl.sipeed.com/SLogic/SLogic32U3/4_Firmware/",
};

/// The analyzers this driver runs, in the C registry's order.
pub static MODELS: [&Model; 2] = [&SLOGIC16U3, &SLOGIC32U3];

impl Model {
    /// The analyzer with this product id.
    pub fn of_product(product_id: u16) -> Option<&'static Model> {
        MODELS.iter().copied().find(|m| m.product_id == product_id)
    }

    /// `slogic_max_rate()`: the highest rate of the mode with `channels`
    /// channels, 0 when there is no such mode.
    pub fn max_rate(&self, channels: u32) -> u64 {
        self.modes.iter().find(|(n, _)| *n == channels).map_or(0, |(_, r)| *r)
    }

    /// The channels of the widest mode, all the analyzer has.
    pub fn channels(&self) -> u32 {
        self.modes.last().map_or(0, |(n, _)| *n)
    }

    /// Whether a serial number is a firmware build time older than the
    /// driver is known to work with. One that is no build time says
    /// nothing.
    pub fn firmware_is_old(&self, serial: &str) -> bool {
        serial.len() == 12
            && serial.bytes().all(|b| b.is_ascii_digit())
            && serial < self.min_firmware
    }

    /// What to tell the owner of an analyzer with this serial number: its
    /// firmware is older than the driver is known to work with, what that
    /// costs and where the update is. `None` for a firmware that is new
    /// enough, or a serial number that is no build time.
    pub fn firmware_advice(&self, serial: &str) -> Option<String> {
        self.firmware_is_old(serial).then(|| {
            format!(
                "firmware {serial} is older than {}, the oldest this driver is known to work \
                 with: a capture may run with the samplerate or the channels of the one before \
                 it. Update it with the vendor's tool, in a browser, at {UPDATE_TOOL_URL} (the \
                 firmware files are at {}).",
                self.min_firmware, self.firmware_url
            )
        })
    }

    /// The narrowest mode with at least `channels` channels.
    pub fn mode_for(&self, channels: u32) -> Option<u32> {
        self.modes.iter().map(|(n, _)| *n).find(|n| *n >= channels)
    }
}

/// `slogic_link_name()`.
pub fn link_name(link: Option<Speed>) -> &'static str {
    match link {
        Some(Speed::Low | Speed::Full) => "FULL(USB1.1)",
        Some(Speed::High) => "HIGH(USB2.0)",
        Some(Speed::Super) => "SUPER(USB3-5G)",
        Some(Speed::SuperPlus) => "SUPER+(USB3-10G)",
        None => "unknown",
    }
}

/// `slogic_link_tag()`: the link in a device's name.
pub fn link_tag(link: Option<Speed>) -> Option<&'static str> {
    Some(match link? {
        Speed::Low | Speed::Full => "12M",
        Speed::High => "480M",
        Speed::Super => "5G",
        Speed::SuperPlus => "10G",
    })
}

/// `slogic_link_max_rate()`: the mode's highest rate, held to what the
/// link carries: about 400 MB/s at 5 Gbit/s and 40 MB/s over USB 2. A
/// link the host does not name is not held back.
pub fn link_max_rate(model: &Model, channels: u32, link: Option<Speed>) -> u64 {
    let limit = model.max_rate(channels);
    let bps = match link {
        Some(Speed::Super) => 3200 * MHZ,
        Some(Speed::High | Speed::Full | Speed::Low) => 320 * MHZ,
        Some(Speed::SuperPlus) | None => 0,
    };
    if limit == 0 || bps == 0 { limit } else { limit.min(bps / u64::from(channels)) }
}

/// `slogic_rate_list()`: the rates of a mode on a link.
pub fn rate_list(model: &Model, channels: u32, link: Option<Speed>) -> Vec<u64> {
    let limit = link_max_rate(model, channels, link);
    model.rates.iter().copied().filter(|r| *r <= limit).collect()
}

/// `vth_to_dac()`: the DAC count of a threshold, which is held to 0 to
/// 6 V.
pub fn vth_to_dac(volts: f64) -> u32 {
    (volts.clamp(0.0, 6.0) / 3.33 / 2.0 * 1024.0 + 0.5) as u32
}

/// `slogic_unitsize()`: bytes of a sample as it is delivered.
pub fn unit_size(channels: u32) -> usize {
    if channels <= 8 { 1 } else { channels as usize / 8 }
}

/// `slogic_bytes_for_samples()`: wire bytes that hold `samples`. A limit
/// too large for the count (a client's "forever") takes all there is.
pub fn bytes_for_samples(channels: u32, samples: u64) -> u64 {
    let bits = u128::from(samples) * u128::from(channels);
    u64::try_from(bits.div_ceil(8)).unwrap_or(u64::MAX)
}

/// `pick_size()`: the transfer size for a stream of `rate_bytes` a
/// second, no more than a capture of `need_raw` bytes takes (0 for one
/// with no end known).
pub fn pick_size(rate_bytes: u64, need_raw: u64) -> usize {
    let mut size = (rate_bytes * XFER_TARGET_US / 1_000_000).next_multiple_of(ALIGN);
    size = size.clamp(ALIGN, XFER_MAX);
    if need_raw != 0 && size > need_raw {
        size = need_raw.next_multiple_of(ALIGN);
    }
    size.max(ALIGN) as usize
}

/// `set_size()`: how long a transfer takes to fill, in ms, 1 at least.
pub fn duration_ms(size: usize, rate_bytes: u64) -> u64 {
    (size as u64 / (rate_bytes / 1000).max(1)).max(1)
}

/// `xfer_timeout()`: how long the transfer behind `others` more is given.
pub fn xfer_timeout(duration_ms: u64, others: usize) -> Duration {
    let ms = (1.3 * duration_ms as f64 * (others + 2) as f64) as u64;
    Duration::from_millis(ms.max(TIMEOUT_FLOOR_MS))
}

/// A transfer size asked for (`transfer_size`): a multiple of 32 KiB, no
/// more than a capture of `need_raw` bytes takes (0 for one with no end
/// known). `None` for one over [`MAX_TRANSFER_SIZE`].
pub fn fixed_size(asked: u64, need_raw: u64) -> Option<usize> {
    if asked == 0 || asked > MAX_TRANSFER_SIZE {
        return None;
    }
    let mut size = asked.next_multiple_of(ALIGN);
    if need_raw != 0 && size > need_raw {
        size = need_raw.next_multiple_of(ALIGN);
    }
    Some(size as usize)
}

/// `submit_ring()`: transfers in flight for a capture of `need_raw` bytes
/// (0 for one with no end known) in transfers of `size`, held to `budget`
/// bytes ([`IN_FLIGHT_BYTES`]) but for [`MIN_IN_FLIGHT`].
pub fn ring(need_raw: u64, size: usize, budget: u64) -> usize {
    let fit = (budget / size as u64) as usize;
    let mut want = MAX_TRANSFERS.min(fit.max(MIN_IN_FLIGHT));
    if need_raw != 0 {
        want = want.min(usize::try_from(need_raw.div_ceil(size as u64)).unwrap_or(want));
    }
    want
}

/// Why a control sequence failed, with libslogic's code for it, which the
/// driver's messages carry.
#[derive(Debug)]
pub enum Fail {
    /// A transfer failed (`SLOGIC_ERR_IO`).
    Io(Error),
    /// The mailbox never had its payload ready (`SLOGIC_ERR_TIMEOUT`).
    Timeout,
    /// No clock base makes the rate (`SLOGIC_ERR`).
    NoBase(u64),
    /// A setting the protocol has no form for (`SLOGIC_ERR_ARG`).
    Arg(&'static str),
}

impl Fail {
    /// libslogic's return code.
    pub fn code(&self) -> i32 {
        match self {
            Fail::NoBase(_) => -1,
            Fail::Arg(_) => -2,
            Fail::Io(_) => -3,
            Fail::Timeout => -4,
        }
    }
}

impl From<Fail> for Error {
    fn from(f: Fail) -> Error {
        match f {
            Fail::Io(e) => e,
            Fail::Timeout => Error::device("the analyzer's mailbox did not answer a command"),
            Fail::NoBase(rate) => {
                Error::Device(format!("the analyzer has no clock base that makes {rate} Hz"))
            }
            Fail::Arg(what) => Error::arg(what),
        }
    }
}

/// What a control sequence gives.
pub type Ctl<T> = std::result::Result<T, Fail>;

/// What a capture sets on the analyzer (`slogic_config`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    /// The mode's channel count.
    pub channels: u32,
    /// The samplerate in Hz.
    pub samplerate: u64,
    /// The threshold in volts.
    pub threshold: f64,
    /// The pattern mode, an index of [`PATTERNS`].
    pub pattern: u32,
}

/// The open analyzer: the transport and the register protocol on it.
pub struct Link {
    t: Box<dyn Transport>,
    model: &'static Model,
}

impl Link {
    /// The protocol of `model` on a transport with the interface claimed.
    pub fn new(t: Box<dyn Transport>, model: &'static Model) -> Self {
        Link { t, model }
    }

    /// The transport, for the sample stream.
    pub fn transport(&mut self) -> &mut dyn Transport {
        self.t.as_mut()
    }

    /// The analyzer.
    pub fn model(&self) -> &'static Model {
        self.model
    }

    fn wr32(&mut self, address: u16, value: u32) -> Ctl<()> {
        let req = ControlRequest::vendor(REQ_REG_WRITE, address, 0);
        self.t.control_out(req, &value.to_le_bytes(), CTRL_TIMEOUT).map_err(Fail::Io)
    }

    /// A register read. A short answer leaves the missing bytes 0.
    fn rd32(&mut self, address: u16) -> Ctl<u32> {
        let req = ControlRequest::vendor(REQ_REG_READ, address, 0);
        let d = self.t.control_in(req, 4, CTRL_TIMEOUT).map_err(Fail::Io)?;
        let mut b = [0u8; 4];
        let n = d.len().min(4);
        b[..n].copy_from_slice(&d[..n]);
        Ok(u32::from_le_bytes(b))
    }

    /// `aux_begin()`: the command written, the header read until its
    /// ready bit, then the payload. The words read, as many as the header
    /// says, one at least and four at most.
    fn aux_begin(&mut self, command: u32) -> Ctl<Vec<u32>> {
        self.wr32(R_AUX, command)?;
        let mut header = 0;
        for _ in 0..AUX_POLL_RETRIES {
            header = self.rd32(R_AUX)?;
            if header >> 16 & 1 == 1 {
                break;
            }
        }
        if header >> 16 & 1 == 0 {
            return Err(Fail::Timeout);
        }
        let words = (((header & 0xffff) >> 9) as usize).div_ceil(4).clamp(1, 4);
        (0..words).map(|i| self.rd32(R_AUX_PAYLOAD + 4 * i as u16)).collect()
    }

    /// `aux_write_confirm()`: the payload written back and read again.
    fn aux_write_confirm(&mut self, payload: &[u32]) -> Ctl<()> {
        for (i, w) in payload.iter().enumerate() {
            self.wr32(R_AUX_PAYLOAD + 4 * i as u16, *w)?;
        }
        for i in 0..payload.len() {
            self.rd32(R_AUX_PAYLOAD + 4 * i as u16)?;
        }
        Ok(())
    }

    /// A command whose payload is one word.
    fn aux_word(&mut self, command: u32, value: u32) -> Ctl<()> {
        let mut payload = self.aux_begin(command)?;
        payload[0] = value;
        self.aux_write_confirm(&payload)
    }

    /// `aux_rate()`: the clock base selected and the divider written.
    /// The analyzer names one base an index and keeps the index selected
    /// until a reset. The walk goes from the index it reports to the
    /// next, back to 0 past one with no base, twice over at most: first
    /// for the 800 MHz base, when the rate divides it, then for any base
    /// the rate divides.
    fn aux_rate(&mut self, want: u64) -> Ctl<()> {
        if want == 0 {
            return Err(Fail::Arg("a samplerate of 0"));
        }
        let mut preferred = (u64::from(PREFERRED_BASE_MHZ) * MHZ)
            .is_multiple_of(want)
            .then_some(PREFERRED_BASE_MHZ);
        let mut payload = self.aux_begin(AUX_CMD_RATE)?;
        if payload.len() < 2 {
            payload.resize(2, 0);
        }
        for tries in 0..16 {
            let index = payload[0] as u16;
            let base_mhz = (payload[0] >> 16) as u16;
            let base = u64::from(base_mhz) * MHZ;
            if tries == 8 {
                preferred = None;
            }
            if base == 0 || !base.is_multiple_of(want) || preferred.is_some_and(|p| p != base_mhz) {
                let next = if base == 0 { 0 } else { index.wrapping_add(1) };
                payload[0] = payload[0] & 0xffff_0000 | u32::from(next);
                self.wr32(R_AUX_PAYLOAD, payload[0])?;
                for (i, w) in payload.iter_mut().enumerate() {
                    *w = self.rd32(R_AUX_PAYLOAD + 4 * i as u16)?;
                }
                continue;
            }
            payload[1] = (base / want - 1) as u32;
            return self.aux_write_confirm(&payload);
        }
        Err(Fail::NoBase(want))
    }

    /// `slogic_reset()`.
    pub fn reset(&mut self) -> Ctl<()> {
        self.wr32(R_CTRL, CTRL_RST)?;
        self.wr32(R_CTRL, CTRL_STOP)
    }

    /// `slogic_configure()`: stopped, then the four settings in their
    /// order.
    pub fn configure(&mut self, c: &Config) -> Ctl<()> {
        self.wr32(R_CTRL, CTRL_STOP)?;
        let mask = u32::MAX >> (32 - c.channels.clamp(1, 32));
        self.aux_word(AUX_CMD_CHANNEL, mask)?;
        self.aux_rate(c.samplerate)?;
        self.aux_word(AUX_CMD_VREF, vth_to_dac(c.threshold))?;
        self.aux_word(AUX_CMD_TEST, c.pattern)
    }

    /// `slogic_run()`.
    pub fn run(&mut self) -> Ctl<()> {
        self.wr32(R_CTRL, CTRL_RUN)
    }

    /// `dev_stop()`: the stop, tried again after 10 ms up to `tries`
    /// times. The analyzer streams into its buffer until it is told, so
    /// every way out of a capture comes through here.
    pub fn stop(&mut self, tries: usize) -> Ctl<()> {
        let mut r = Ok(());
        for _ in 0..tries {
            r = self.wr32(R_CTRL, CTRL_STOP);
            if r.is_ok() {
                return r;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        log::warn!(target: LOG_TARGET, "device STOP failed after {tries} tries");
        r
    }

    /// `dev_prepare()`: reset, the endpoint's halt cleared, configured;
    /// the start of every run.
    pub fn prepare(&mut self, c: &Config) -> Ctl<()> {
        self.reset()?;
        self.clear_halt();
        self.configure(c)
    }

    /// The sample endpoint's halt cleared; a failure is only logged.
    pub fn clear_halt(&mut self) {
        if let Err(e) = self.t.clear_halt(self.model.ep_in) {
            log::debug!(target: LOG_TARGET, "clear_halt: {}", crate::usb::libusb_error_name(&e));
        }
    }

    /// `drain_ep()`: what an earlier capture left in the endpoint, read
    /// until a read of 50 ms brings nothing.
    pub fn drain(&mut self) {
        for _ in 0..DRAIN_LOOPS {
            match self.t.bulk_in(self.model.ep_in, DRAIN_CHUNK, Duration::from_millis(50)) {
                Ok(d) if !d.is_empty() => {}
                _ => break,
            }
        }
    }
}

/// A single stage trigger over the wire's samples (`slogic_trigger`):
/// every condition must hold on one sample, edges against the sample
/// before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TriggerSpec {
    lvl_mask: u32,
    lvl_val: u32,
    rise: u32,
    fall: u32,
    any: u32,
}

impl TriggerSpec {
    /// Adds a condition on `channel`. False for a match the analyzer's
    /// trigger has no form for.
    pub fn add(&mut self, channel: usize, m: TriggerMatch) -> bool {
        let Some(bit) = u32::try_from(channel).ok().and_then(|c| 1u32.checked_shl(c)) else {
            return false;
        };
        match m {
            TriggerMatch::Zero => self.lvl_mask |= bit,
            TriggerMatch::One => {
                self.lvl_mask |= bit;
                self.lvl_val |= bit;
            }
            TriggerMatch::Rising => self.rise |= bit,
            TriggerMatch::Falling => self.fall |= bit,
            TriggerMatch::Edge => self.any |= bit,
            _ => return false,
        }
        true
    }

    /// No condition at all.
    pub fn is_empty(&self) -> bool {
        *self == TriggerSpec::default()
    }

    fn has_edges(&self) -> bool {
        self.rise | self.fall | self.any != 0
    }

    fn levels(&self, s: u32) -> bool {
        (s ^ self.lvl_val) & self.lvl_mask == 0
    }

    /// `trig_match()`: `s` after `p`.
    fn matches(&self, p: u32, s: u32) -> bool {
        self.levels(s)
            && self.rise & !(!p & s) == 0
            && self.fall & !(p & !s) == 0
            && self.any & !(p ^ s) == 0
    }
}

/// What the accounting makes of the stream.
#[derive(Debug, PartialEq, Eq)]
pub enum Out<'a> {
    /// Samples, [`unit_size`] bytes each.
    Samples(&'a [u8]),
    /// The trigger, before the sample it fired on.
    Trigger,
}

/// The accounting of a capture's stream (`slogic_acc`): the bytes dropped
/// at the start, the trigger and the samples kept from before it, and
/// the sample limit to the sample.
pub struct Acc {
    channels: u32,
    /// Bytes of a delivered sample.
    unit: usize,
    /// Bytes of a sample on the wire, 0 below 8 channels.
    wire_unit: usize,
    limit: u64,
    delivered: u64,
    drop_init: usize,
    drop_left: usize,
    /// A sample cut by the end of a transfer.
    carry: Vec<u8>,
    trigger: Option<TriggerSpec>,
    prev: Option<u32>,
    armed: bool,
    triggered: bool,
    trig_index: u64,
    /// The samples before the trigger, a ring of delivered samples.
    pre: Vec<u8>,
    pre_cap: usize,
    pre_head: usize,
    pre_fill: usize,
}

/// Samples unpacked at once below 8 channels.
const SCRATCH_SAMPLES: usize = 1 << 16;
/// `ACC_PRE_MAX_BYTES`.
const PRE_MAX_BYTES: u64 = 1 << 30;

impl Acc {
    /// `slogic_acc_init()`: a capture of `limit` samples (0 for no limit)
    /// in the mode of `channels`, with `pretrigger` samples kept from
    /// before the trigger, which is armed once they are in, so that it
    /// sits at that sample of what is delivered.
    pub fn new(
        channels: u32,
        limit: u64,
        trigger: Option<TriggerSpec>,
        pretrigger: u64,
        first_drop: usize,
    ) -> Acc {
        let unit = unit_size(channels);
        let trigger = trigger.filter(|t| !t.is_empty());
        let mut pre_cap = 0;
        if trigger.is_some() {
            let mut pre = pretrigger;
            if limit != 0 {
                pre = pre.min(limit);
            }
            pre_cap = pre.min(PRE_MAX_BYTES / unit as u64) as usize;
        }
        Acc {
            channels,
            unit,
            wire_unit: if channels >= 8 { channels as usize / 8 } else { 0 },
            limit,
            delivered: 0,
            drop_init: first_drop,
            drop_left: first_drop,
            carry: Vec::new(),
            trigger,
            prev: None,
            armed: pre_cap == 0,
            triggered: false,
            trig_index: 0,
            pre: vec![0; pre_cap * unit],
            pre_cap,
            pre_head: 0,
            pre_fill: 0,
        }
    }

    /// Whether the capture has a trigger.
    pub fn has_trigger(&self) -> bool {
        self.trigger.is_some()
    }

    /// Whether the trigger fired.
    pub fn triggered(&self) -> bool {
        self.triggered
    }

    /// The sample the trigger is at, of those delivered.
    pub fn trigger_index(&self) -> u64 {
        self.trig_index
    }

    /// Samples delivered.
    pub fn delivered(&self) -> u64 {
        self.delivered
    }

    /// Bytes of a delivered sample.
    pub fn unit(&self) -> usize {
        self.unit
    }

    /// `acc_done()`: the limit is met.
    pub fn done(&self) -> bool {
        self.limit != 0 && self.delivered >= self.limit
    }

    /// `slogic_acc_rearm()`: everything received is forgotten, for a run
    /// started again before anything was delivered.
    pub fn rearm(&mut self) {
        self.drop_left = self.drop_init;
        self.carry.clear();
        self.armed = self.pre_cap == 0;
        self.triggered = false;
        self.pre_head = 0;
        self.pre_fill = 0;
        self.delivered = 0;
        self.prev = None;
    }

    /// Samples in `len` wire bytes that start at a sample.
    fn samples_in(&self, len: usize) -> usize {
        match self.wire_unit {
            0 => len * (8 / self.channels as usize),
            unit => len / unit,
        }
    }

    /// The sample at `index` of wire bytes that start at a sample.
    fn sample(&self, p: &[u8], index: usize) -> u32 {
        if self.wire_unit == 0 {
            let per_byte = 8 / self.channels as usize;
            let shift = (index % per_byte) * self.channels as usize;
            u32::from(p[index / per_byte] >> shift) & (u32::MAX >> (32 - self.channels))
        } else {
            let q = &p[index * self.wire_unit..(index + 1) * self.wire_unit];
            q.iter().rev().fold(0, |v, b| v << 8 | u32::from(*b))
        }
    }

    /// `slogic_unpack_range()`: `n` samples from sample `first` of `p`,
    /// as they are delivered.
    fn unpack(&self, p: &[u8], first: usize, n: usize, out: &mut Vec<u8>) {
        if self.wire_unit != 0 {
            out.extend_from_slice(&p[first * self.wire_unit..(first + n) * self.wire_unit]);
        } else if self.channels == 4 {
            // Two samples a byte: half of one at either end, whole bytes
            // between.
            let (mut i, end) = (first, first + n);
            if i < end && i % 2 == 1 {
                out.push(p[i / 2] >> 4);
                i += 1;
            }
            for b in &p[i / 2..end / 2] {
                out.extend_from_slice(&[b & 0xf, b >> 4]);
            }
            if end > i && end % 2 == 1 {
                out.push(p[end / 2] & 0xf);
            }
        } else {
            out.extend((first..first + n).map(|i| self.sample(p, i) as u8));
        }
    }

    fn emit(&mut self, samples: &[u8], out: &mut dyn FnMut(Out<'_>)) {
        if samples.is_empty() {
            return;
        }
        out(Out::Samples(samples));
        self.delivered += (samples.len() / self.unit) as u64;
    }

    /// `acc_deliver()`: `n` samples from sample `first` of `p`, as far as
    /// the limit lets them.
    fn deliver(&mut self, p: &[u8], first: usize, n: usize, out: &mut dyn FnMut(Out<'_>)) {
        let mut n = n;
        if self.limit != 0 {
            n = n.min(usize::try_from(self.limit - self.delivered).unwrap_or(n));
        }
        if self.wire_unit != 0 {
            self.emit(&p[first * self.wire_unit..(first + n) * self.wire_unit], out);
            return;
        }
        let mut scratch = Vec::with_capacity(n.min(SCRATCH_SAMPLES));
        let mut first = first;
        while n > 0 {
            let c = n.min(SCRATCH_SAMPLES);
            scratch.clear();
            self.unpack(p, first, c, &mut scratch);
            self.emit(&scratch, out);
            first += c;
            n -= c;
        }
    }

    /// `acc_pre_push()`: the last of `n` samples from `first` are kept in
    /// the ring of those before the trigger.
    fn pre_push(&mut self, p: &[u8], first: usize, n: usize) {
        if self.pre_cap == 0 {
            return;
        }
        let (mut first, mut n) = (first, n);
        if n > self.pre_cap {
            first += n - self.pre_cap;
            n = self.pre_cap;
        }
        let mut piece = Vec::new();
        while n > 0 {
            let seg = n.min(self.pre_cap - self.pre_head);
            piece.clear();
            self.unpack(p, first, seg, &mut piece);
            let at = self.pre_head * self.unit;
            self.pre[at..at + piece.len()].copy_from_slice(&piece);
            self.pre_head = (self.pre_head + seg) % self.pre_cap;
            self.pre_fill = (self.pre_fill + seg).min(self.pre_cap);
            first += seg;
            n -= seg;
        }
    }

    /// `acc_pre_flush()`: the kept samples go out, oldest first.
    fn pre_flush(&mut self, out: &mut dyn FnMut(Out<'_>)) {
        if self.pre_fill == 0 {
            return;
        }
        let start = (self.pre_head + self.pre_cap - self.pre_fill) % self.pre_cap;
        let seg = self.pre_fill.min(self.pre_cap - start);
        let pre = std::mem::take(&mut self.pre);
        self.emit(&pre[start * self.unit..(start + seg) * self.unit], out);
        self.emit(&pre[..(self.pre_fill - seg) * self.unit], out);
        self.pre = pre;
        self.pre_fill = 0;
    }

    /// The first sample at or after `first` of `p` on which the trigger
    /// fires. Edges are taken against the sample before, across calls;
    /// the first sample of a capture can only meet levels.
    ///
    /// The C scan (`slogic_trigger_scan()`) skips every word of 64 bits
    /// in which no bit of the trigger's changes, reasoning that the
    /// sample before was looked at and did not match. The sample before
    /// the first one scanned was not looked at, when samples were kept
    /// from before the trigger: so there a level that already holds does
    /// not fire in C until a bit of it changes, or fires at once, by
    /// where the scan starts in its word. Here it fires at once.
    fn scan(&mut self, p: &[u8], first: usize) -> Option<usize> {
        let spec = self.trigger?;
        let n = self.samples_in(p.len());
        let mut i = first;
        if i >= n {
            return None;
        }
        let mut prev = if let Some(prev) = self.prev {
            prev
        } else {
            let s0 = self.sample(p, i);
            if !spec.has_edges() && spec.levels(s0) {
                return Some(i);
            }
            i += 1;
            s0
        };
        let mut found = None;
        while i < n {
            let s = self.sample(p, i);
            if spec.matches(prev, s) {
                found = Some(i);
                break;
            }
            prev = s;
            i += 1;
        }
        self.prev = Some(prev);
        found
    }

    /// `acc_process()`: wire bytes that start at a sample and end at one.
    fn process(&mut self, p: &[u8], out: &mut dyn FnMut(Out<'_>)) {
        let n = self.samples_in(p.len());
        if self.trigger.is_none() || self.triggered {
            self.deliver(p, 0, n, out);
            return;
        }
        let mut from = 0;
        if !self.armed {
            // The samples before the trigger fill up before it is armed.
            from = (self.pre_cap - self.pre_fill).min(n);
            self.pre_push(p, 0, from);
            if self.pre_fill < self.pre_cap {
                return;
            }
            self.armed = true;
            // An edge right after them counts.
            if from > 0 {
                self.prev = Some(self.sample(p, from - 1));
            }
        }
        let Some(at) = self.scan(p, from) else {
            self.pre_push(p, from, n - from);
            return;
        };
        self.pre_push(p, from, at - from);
        self.triggered = true;
        self.pre_flush(out);
        self.trig_index = self.delivered;
        out(Out::Trigger);
        self.deliver(p, at, n - at, out);
    }

    /// `slogic_acc_feed()`: one transfer's bytes. True when the limit is
    /// met.
    pub fn feed(&mut self, packed: &[u8], out: &mut dyn FnMut(Out<'_>)) -> bool {
        if self.done() {
            return true;
        }
        let dropped = self.drop_left.min(packed.len());
        self.drop_left -= dropped;
        let mut packed = &packed[dropped..];
        if packed.is_empty() {
            return false;
        }
        if self.wire_unit == 0 {
            self.process(packed, out);
            return self.done();
        }
        // The sample a transfer's end cut comes first.
        if !self.carry.is_empty() {
            let take = (self.wire_unit - self.carry.len()).min(packed.len());
            self.carry.extend_from_slice(&packed[..take]);
            packed = &packed[take..];
            if self.carry.len() < self.wire_unit {
                return false;
            }
            let carry = std::mem::take(&mut self.carry);
            self.process(&carry, out);
            if self.done() {
                return true;
            }
        }
        let whole = packed.len() - packed.len() % self.wire_unit;
        if whole > 0 {
            self.process(&packed[..whole], out);
            if self.done() {
                return true;
            }
        }
        self.carry.extend_from_slice(&packed[whole..]);
        false
    }
}

/// The throughput of a capture: a least squares fit of the bytes received
/// against the time (`slogic_ratefit`), whose slope is the link's rate
/// whatever a transfer holds and however long the first one took.
#[derive(Clone, Copy, Debug, Default)]
pub struct RateFit {
    n: u32,
    mx: f64,
    my: f64,
    ctt: f64,
    ctb: f64,
    first: f64,
    last: f64,
    bytes: u64,
}

impl RateFit {
    /// A transfer of `bytes` completed `t_us` microseconds after the run.
    pub fn add(&mut self, t_us: f64, bytes: u64) {
        if bytes == 0 {
            return;
        }
        if self.n == 0 {
            self.first = t_us;
        }
        self.bytes += bytes;
        self.last = t_us;
        let (x, y) = (t_us - self.first, self.bytes as f64);
        self.n += 1;
        let dx = x - self.mx;
        self.mx += dx / f64::from(self.n);
        let dy = y - self.my;
        self.my += dy / f64::from(self.n);
        self.ctt += dx * (x - self.mx);
        self.ctb += dx * (y - self.my);
    }

    /// Transfers with samples.
    pub fn count(&self) -> u32 {
        self.n
    }

    /// Bytes received.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// From the first transfer with samples to the last, in ms.
    pub fn span_ms(&self) -> f64 {
        if self.n == 0 { 0.0 } else { (self.last - self.first) / 1000.0 }
    }

    /// The rate in MB/s, and how long after the run the samples began in
    /// ms; `None` with fewer than two transfers at different times.
    pub fn get(&self) -> Option<(f64, f64)> {
        if self.n < 2 || self.ctt <= 0.0 {
            return None;
        }
        let slope = self.ctb / self.ctt;
        if slope <= 0.0 {
            return None;
        }
        let t0 = self.first + self.mx - self.my / slope;
        Some((slope, (t0 / 1000.0).max(0.0)))
    }
}

/// How a capture ended (`slogic_end`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The limit was met, or a capture without one was stopped.
    Ok,
    /// Stopped before the limit.
    Stopped,
    /// Stopped while waiting for the trigger.
    NoTrigger,
    /// It failed, for this reason.
    Error(&'static str),
}

/// The line every program built on libslogic logs at a capture's end
/// (`slogic_report_format()`), which the vendor's tools read.
pub struct Report<'a> {
    /// The analyzer and what was set.
    pub model: &'a Model,
    /// The capture's settings.
    pub config: Config,
    /// How it ended.
    pub end: End,
    /// Samples delivered.
    pub samples: u64,
    /// The sample limit.
    pub limit: u64,
    /// The throughput.
    pub fit: RateFit,
    /// The transfer size.
    pub size: usize,
    /// Transfers in flight.
    pub ring: usize,
    /// Runs started again.
    pub rearms: u32,
    /// The sample the trigger is at, when it fired.
    pub trigger: Option<u64>,
    /// The most bytes that waited between the transfers and their
    /// consumer.
    pub backlog_peak: usize,
}

impl Report<'_> {
    /// The rate the analyzer sends at, in MB/s.
    pub fn expected_mbps(&self) -> f64 {
        (self.config.samplerate * u64::from(self.config.channels) / 8) as f64 / 1e6
    }

    /// `slogic-report v1 key=value ...`.
    pub fn line(&self) -> String {
        let end = match self.end {
            End::Ok => "ok".to_owned(),
            End::Stopped => "stopped".to_owned(),
            End::NoTrigger => "notrig".to_owned(),
            End::Error(reason) => format!("error:{reason}"),
        };
        let (mbps, cold) = match self.fit.get() {
            Some((mbps, cold)) => (format!("{mbps:.1}"), format!("{cold:.1}")),
            None => ("nan".to_owned(), "nan".to_owned()),
        };
        let trigger = match self.trigger {
            Some(at) => format!("at:{at},pre:{at}"),
            None => "none".to_owned(),
        };
        format!(
            "slogic-report v1 model={} ch={} rate_mhz={} end={end} samples={}/{} bytes={} \
             mbps={mbps} exp_mbps={:.1} fit_n={} span_ms={:.1} cold_ms={cold} xfer={}x{} \
             rearms={} trig={trigger} q_peak_mb={:.1}",
            self.model.name.replace(' ', "_"),
            self.config.channels,
            self.config.samplerate as f64 / 1e6,
            self.samples,
            self.limit,
            self.fit.bytes(),
            self.expected_mbps(),
            self.fit.count(),
            self.fit.span_ms(),
            self.size,
            self.ring,
            self.rearms,
            self.backlog_peak as f64 / 1e6,
        )
    }
}
