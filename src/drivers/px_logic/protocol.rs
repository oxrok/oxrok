// Counterpart in sigrok:
//   libsigrok/src/hardware/px-logic/protocol.c,
//   libsigrok/src/hardware/px-logic/protocol.h,
//   libsigrok/src/hardware/px-logic/api.c (the variants, the rates),
//   Copyright (C) 2024-2026 PXView Developers <913461865@qq.com>,
//   Copyright (C) 2026 dogtopus <dogtopus@users.noreply.github.com>
//   (libsigrok a6d636fa).
// This file is a port of the sigrok counterpart, GPL-3.0-or-later like it.

//! The PX Logic protocol, as `protocol.c` of sigrok pull request 284 speaks
//! it, with the register names of its author's notes (`dogtopus/pxlogic`).
//!
//! The analyzer is a WCH CH569 MCU in front of an FPGA. Interface 0 has
//! three pairs of bulk endpoints: 1 for the registers, 2 IN for the
//! samples, 3 OUT for firmware.
//!
//! **Registers** are 32 bits. A request is 16 bytes on endpoint 1 OUT,
//! four little endian words: `fefe0001` to read or `fefe0000` to write,
//! the length 8, the address, the value; the answer, 16 bytes on endpoint
//! 1 IN, carries the value read, or `fefefefe` once a write is done.
//! Addresses under `2000` are the FPGA's (the sampler), from `2000` the
//! MCU's (the USB side).
//!
//! **Firmware**: the MCU reports its firmware's version in
//! `MCU_FW_VERSION`. The scan uploads `px-logic-mcu.fw` when it is not
//! [`MCU_FW_VERSION`], restarts the MCU, which then leaves the bus and
//! comes back, and the open waits for it. The FPGA forgets its bitstream
//! at power off: the open uploads `px-logic-fpga-stage1.fw` and
//! `px-logic-fpga-stage2.fw` when three registers do not read as a
//! running FPGA's, and always after the MCU restarted. An upload writes
//! the window (`FWRAM_WRITE_START`, `_END`, which holds the padded length,
//! and `_BANK`) and sends the padded image on endpoint 3.
//!
//! The vendor ties each MCU firmware to the host's protocol, and the C
//! driver trusts whatever file is installed under the name. [`MCU_IMAGES`]
//! is what this driver knows of the files: the SHA-256 of the MCU images
//! the extractor of sigrok-util pull request 19 has pinned, with the
//! version each one is (see [`check_mcu_image`]).
//!
//! **A capture** writes `STOP` `ffffffff`, the settings, `SAMPLER_RESET`,
//! the trigger and `STOP` 0, then polls vendor request `b0` until it
//! reports where the trigger is (`pos_real`, not 0), and reads the
//! samples from endpoint 2: frames of 64 samples, a little endian word of
//! 64 bits per enabled channel in order, bit `k` being sample `k`
//! ([`transpose`]).

use crate::core::{Error, Result};
use crate::usb::{ControlRequest, Transport, libusb_error_name};
use std::time::Duration;

/// The target of this driver's log records.
pub(crate) const LOG_TARGET: &str = "px-logic";

/// `PXLOGIC_VID`, `PXLOGIC_PID`: the shared libusb id, which current
/// firmware has.
pub const VID: u16 = 0x16c0;
/// See [`VID`].
pub const PID: u16 = 0x05dc;
/// `PXLOGIC_OLD_VID`, `PXLOGIC_OLD_PID`: the ids of older firmware.
pub const OLD_VID: u16 = 0x1a86;
/// See [`OLD_VID`].
pub const OLD_PID: u16 = 0x5237;
/// The manufacturer string that tells the analyzer from other devices on
/// the shared id.
pub const MANUFACTURER: &str = "PX";
/// `USB_INTERFACE_MAIN`.
pub const INTERFACE: u8 = 0;

/// `EP_REG`, both ways.
pub const EP_REG_OUT: u8 = 0x01;
/// See [`EP_REG_OUT`].
pub const EP_REG_IN: u8 = 0x81;
/// `EP_FIFO_SAMPLE`, IN.
pub const EP_SAMPLES: u8 = 0x82;
/// `EP_FIFO_FWRAM`, OUT.
pub const EP_FWRAM: u8 = 0x03;
/// `EP0_CMD_GET_TRIGGER_STATUS`.
pub const REQ_TRIGGER_STATUS: u8 = 0xb0;

/// `REQ_TIMEOUT`: a register request's and a bitstream's.
pub const REQ_TIMEOUT: Duration = Duration::from_millis(1000);
/// The MCU image's timeout. The C driver's `MCU_PROGRAM_DELAY` is 100 ms
/// and it restarts the MCU whatever went out by then; the vendor's
/// `PXView` sends the image with no timeout at all (`usb_wr_data_update()`
/// with 0) and restarts the MCU only once the whole image went out. A
/// cut in the middle of the image is the dangerous case, so this driver
/// waits as long as a device writing 48 KiB of its flash may plausibly
/// take, and a device that never takes the rest costs one scan this long.
pub const MCU_PROGRAM_TIMEOUT: Duration = Duration::from_secs(10);
/// `POLL_TIMEOUT`, the C driver's timeout of a trigger poll and its pause
/// between two. oxrok waits longer for the answer
/// ([`TRIGGER_STATUS_TIMEOUT`]).
pub const POLL_INTERVAL: Duration = Duration::from_millis(5);
/// A trigger poll's timeout. The C driver's 5 ms is less than a busy host
/// can hold a control transfer up for; a late answer then costs it one
/// poll and a logged error.
pub const TRIGGER_STATUS_TIMEOUT: Duration = Duration::from_millis(500);
/// `FPGA_CHECK_PERIOD_US`, `FPGA_CHECK_COUNT`: the wait for a bitstream
/// to run.
pub const FPGA_CHECK_PERIOD: Duration = Duration::from_millis(10);
/// See [`FPGA_CHECK_PERIOD`].
pub const FPGA_CHECK_COUNT: usize = 200;
/// `MCU_CHECK_PERIOD_US`, `MCU_CHECK_COUNT`: the wait for the analyzer
/// to come back after its MCU restarted.
pub const MCU_CHECK_PERIOD: Duration = Duration::from_millis(200);
/// See [`MCU_CHECK_PERIOD`].
pub const MCU_CHECK_COUNT: usize = 25;
/// `NUM_SIMUL_XFERS`: sample transfers in flight.
pub const NUM_XFERS: usize = 32;

const KEY_READ: u32 = 0xfefe_0001;
const KEY_WRITE: u32 = 0xfefe_0000;
const PACKET_LEN: u32 = 8;
const WRITE_ACK: u32 = 0xfefe_fefe;

pub const REG_MODE: u32 = 0x0000;
pub const REG_PWM_VREF_PERIOD: u32 = 0x0004;
pub const REG_PWM_VREF_DUTY: u32 = 0x0008;
pub const REG_CHANNEL_EN: u32 = 0x0010;
pub const REG_CLK_CONF: u32 = 0x0014;
pub const REG_CLK_DIV: u32 = 0x0018;
pub const REG_SAMPLE_BUFFER_SIZE: u32 = 0x001c;
pub const REG_STOP: u32 = 0x0020;
pub const REG_TRIG_LOW: u32 = 0x0024;
pub const REG_TRIG_HIGH: u32 = 0x0028;
pub const REG_TRIG_RISING: u32 = 0x002c;
pub const REG_TRIG_FALLING: u32 = 0x0030;
pub const REG_TRIG_EXT_MODE: u32 = 0x003c;
pub const REG_PWM0_CONF: u32 = 0x0040;
pub const REG_PWM0_PERIOD: u32 = 0x0044;
pub const REG_PWM0_DUTY: u32 = 0x0048;
pub const REG_PWM1_CONF: u32 = 0x004c;
pub const REG_PWM1_PERIOD: u32 = 0x0050;
pub const REG_PWM1_DUTY: u32 = 0x0054;
pub const REG_TRIG_OUT_EN: u32 = 0x0058;
pub const REG_XFER_BUFFER_SIZE: u32 = 0x2008;
pub const REG_FWRAM_WRITE_START: u32 = 0x2018;
pub const REG_FWRAM_WRITE_END: u32 = 0x201c;
pub const REG_FWRAM_WRITE_BANK: u32 = 0x2020;
pub const REG_NUM_SAMPLES_LO: u32 = 0x2024;
pub const REG_NUM_SAMPLES_HI: u32 = 0x2028;
pub const REG_SAMPLER_RESET: u32 = 0x202c;
pub const REG_MCU_RESET: u32 = 0x2030;
pub const REG_MCU_FW_VERSION: u32 = 0x2034;
pub const REG_ENABLED_NUM_CH: u32 = 0x204c;
pub const REG_TRIG_POINT: u32 = 0x2050;
pub const REG_DEV_VARIANT: u32 = 0x2058;

const MODE_INIT: u32 = 1 << 0;
const MODE_STREAMING: u32 = 1 << 1;
const MODE_INIT2: u32 = 1 << 2;
const MODE_FILTER_EN: u32 = 1 << 3;
const MODE_UNK_4: u32 = 1 << 4;
const CLK_CONF_SELECT: u32 = 0x7;
const CLK_CONF_EDGE: u32 = 1 << 3;

const FWRAM_MCU_PROG_FLASH: u32 = 0;
const FWRAM_FPGA_CFGRAM: u32 = 4;
const FWRAM_ADDR_MCU_USER: u32 = 0xc000;
const FWRAM_SIZE_MCU_USER: usize = 0xc000;

/// `MCU_FW_NAME`.
pub const MCU_FW_NAME: &str = "px-logic-mcu.fw";
/// `FPGA_STAGE1_NAME`.
pub const FPGA_STAGE1_NAME: &str = "px-logic-fpga-stage1.fw";
/// `FPGA_STAGE2_NAME`.
pub const FPGA_STAGE2_NAME: &str = "px-logic-fpga-stage2.fw";
/// `MCU_FW_VERSION`: the MCU firmware this driver's protocol is.
pub const MCU_FW_VERSION: u32 = 0x5690_0028;

/// MCU images by SHA-256, with the version each one is. Both are
/// `SCI_LOGIC.bin` of the vendor's `PXLogic/PXView`, as the extractor of
/// sigrok-util pull request 19 pins it: at `0ac8c55b` (version
/// `56900027`, its first commit) and at `8be58dea` (`56900028`, its
/// second; `pxlogic.h` there says `FIRMWARE_VERSION 0x56900028`). The
/// file was the same at the vendor's `main` on 2026-12-14.
pub const MCU_IMAGES: &[(&str, u32)] = &[
    ("da9b1e4912d3bc3757aa1d1ef71c4a19971bdc7ab66a6d31a9754fa82769ceaa", 0x5690_0028),
    ("75d1d38a9ea4bddef6bd41637939ee27028b75c86bbf504350fddad1129aa5ae", 0x5690_0027),
];
/// The FPGA stages by SHA-256 (`hspi_ddr_RST.bin`, `hspi_ddr.bin`), the
/// same at both of those commits.
pub const FPGA_IMAGES: &[(&str, &str)] = &[
    (FPGA_STAGE1_NAME, "1b4bf398a4cafd9d2fb0f118982ebc064db22ebdd50db36097610f82ec45ec69"),
    (FPGA_STAGE2_NAME, "aa2fb803a46886dc77633c7e6fec87ca0a699a3db6a7d22732d3084bd76dd514"),
];

/// SHA-256 as lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data).iter().fold(String::new(), |mut s, b| {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// What is known of an MCU image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McuImage {
    /// The firmware this driver speaks to.
    Wanted,
    /// A vendor image of another version: uploaded, the MCU would come
    /// back at that version and the scan upload it again for ever, or
    /// run a protocol this driver does not speak.
    Other(u32),
    /// No image this driver knows: uploaded, as the C driver does, with a
    /// note.
    Unknown,
}

/// `image`, the contents of [`MCU_FW_NAME`], against `known` (the hash and
/// version pairs of [`MCU_IMAGES`]).
pub fn check_mcu_image(image: &[u8], known: &[(&str, u32)]) -> McuImage {
    let sum = sha256_hex(image);
    match known.iter().find(|(h, _)| *h == sum) {
        Some((_, v)) if *v == MCU_FW_VERSION => McuImage::Wanted,
        Some((_, v)) => McuImage::Other(*v),
        None => McuImage::Unknown,
    }
}

/// The variants, by `DEV_VARIANT` (`variant_names[]` and the tables
/// beside it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    /// `variant_names[]`.
    pub name: &'static str,
    /// `variant_logic_channels[]`.
    pub channels: usize,
    /// `variant_samplerate_cutoff[]`: how many of [`SAMPLERATES`] it lists.
    pub rates: usize,
    /// `variant_depth[]`: the sample memory, in bits.
    pub depth: u64,
}

/// `VARIANT_32` to `VARIANT_16_BASE`.
pub const VARIANTS: [Variant; 4] = [
    Variant { name: "Logic 32", channels: 32, rates: 16, depth: 4_000_000_000 },
    Variant { name: "Logic 16 Pro", channels: 16, rates: 16, depth: 4_000_000_000 },
    Variant { name: "Logic 16 Plus", channels: 16, rates: 14, depth: 2_000_000_000 },
    Variant { name: "Logic 16 Base", channels: 16, rates: 12, depth: 1_000_000_000 },
];

/// `samplerates[]`.
pub const SAMPLERATES: [u64; 16] = [
    1_000_000,
    2_000_000,
    4_000_000,
    5_000_000,
    10_000_000,
    20_000_000,
    25_000_000,
    50_000_000,
    100_000_000,
    125_000_000,
    200_000_000,
    250_000_000,
    400_000_000,
    500_000_000,
    800_000_000,
    1_000_000_000,
];

/// `clk_conf_table[]`: the base clocks, by `CLK_CONF` select.
pub const CLOCKS: [u64; 8] = [
    1_000_000_000,
    500_000_000,
    250_000_000,
    125_000_000,
    800_000_000,
    400_000_000,
    200_000_000,
    100_000_000,
];
const CLK_100MHZ: u32 = 7;

/// `VREF_MIN`, `VREF_MAX`, `VREF_STEP`, `VREF_DEFAULT`.
pub const VREF_MIN: f64 = 0.1;
/// See [`VREF_MIN`].
pub const VREF_MAX: f64 = 6.0;
/// See [`VREF_MIN`].
pub const VREF_STEP: f64 = 0.1;
/// See [`VREF_MIN`].
pub const VREF_DEFAULT: f64 = 2.0;
/// `FPGA_VCCIO`, `FPGA_INPUT_VDIV`: the highest threshold the reference
/// reaches, its duty at 100 %.
pub const VREF_REACH: f64 = 3.334 / 0.5;
const FPGA_F_PWM_VREF: f64 = 120e6;
const FPGA_PWM_VREF_PERIOD: f64 = 10e3;
/// `FPGA_F_PWM`: the PWM outputs' clock.
pub const FPGA_F_PWM: f64 = 125e6;

/// `trigger_slopes[]`, by `TRIG_EXT_MODE`.
pub const TRIGGER_SLOPES: [&str; 6] = ["off", "r", "1", "f", "0", "e"];
/// `clock_edges[]`.
pub const CLOCK_EDGES: [&str; 2] = ["rising", "falling"];

/// `conf_compute_pwm()`: the period and duty registers of a PWM of
/// `freq` Hz and `duty` (0 to 1) on a clock of `clk` Hz. The period
/// wraps below 0 for a frequency over the clock, as in C.
pub fn compute_pwm(clk: f64, freq: f64, duty: f64) -> Option<(u32, u32)> {
    if freq == 0.0 {
        return None;
    }
    // `uint32_t period = round(clk / freq)`.
    let period = c_u32(f64::round(clk / freq));
    Some((period.wrapping_sub(1), c_u32(f64::round(duty * f64::from(period)))))
}

/// A double stored in a `uint32_t`, as x86-64 converts one: through a
/// 64-bit integer, keeping its low 32 bits.
fn c_u32(v: f64) -> u32 {
    if v.is_nan() || v >= 18_446_744_073_709_551_616.0 || v < -9_223_372_036_854_775_808.0 {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let wide = if v >= 9_223_372_036_854_775_808.0 { v as u64 } else { v as i64 as u64 };
    wide as u32
}

/// The threshold's PWM registers for `volts`.
pub fn compute_vref(volts: f64) -> (u32, u32) {
    compute_pwm(FPGA_F_PWM_VREF, FPGA_PWM_VREF_PERIOD, volts * 0.5 / 3.334)
        .expect("the reference's frequency is not 0")
}

/// `conf_compute_sampler_clock()`: `CLK_CONF` and `CLK_DIV` of a rate,
/// or `None` with the C driver's message for one the clocks cannot make.
pub fn sampler_clock(samplerate: u64, invert: bool) -> std::result::Result<(u32, u32), String> {
    let (select, div) = if samplerate < 100_000_000 {
        let div = 100_000_000u64.checked_div(samplerate).map_or(u64::MAX, |q| q.wrapping_sub(1));
        if samplerate == 0 || 100_000_000 / (div + 1) != samplerate {
            return Err(format!("Cannot determine divider value from samplerate {samplerate}."));
        }
        (CLK_100MHZ, div as u32)
    } else {
        let Some(select) = CLOCKS.iter().position(|c| *c == samplerate) else {
            return Err(format!("Cannot determine clock config from samplerate {samplerate}."));
        };
        (select as u32, 0)
    };
    Ok((select | if invert { CLK_CONF_EDGE } else { 0 }, div))
}

/// `px_logic_receive_config()`'s reading of the clock registers.
pub fn samplerate_of(clk_conf: u32, clk_div: u32) -> u64 {
    let select = clk_conf & CLK_CONF_SELECT;
    if select != CLK_100MHZ {
        if clk_div != 0 {
            log::info!(
                target: LOG_TARGET,
                "Custom sampling clock configuration is not supported yet. Falling back to a safe default."
            );
            return 125_000_000;
        }
        return CLOCKS[select as usize];
    }
    match clk_div {
        99 => 1_000_000,
        49 => 2_000_000,
        24 => 4_000_000,
        19 => 5_000_000,
        9 => 10_000_000,
        4 => 20_000_000,
        3 => 25_000_000,
        1 => 50_000_000,
        0 => 100_000_000,
        _ => {
            log::info!(
                target: LOG_TARGET,
                "Irregular divider is not supported yet. Falling back to a safe default."
            );
            125_000_000
        }
    }
}

/// `MAX_BUF_SIZE_HS`, `MAX_BUF_SIZE_SS`.
const MAX_BUF_HS: u64 = 4_800_000 / 8;
const MAX_BUF_SS: u64 = 4 * 1024 * 1024;

/// `conf_compute_buf_size()`: about 10 ms of samples, at most what the
/// link takes, in whole pages of every channel's stripes. Under 3.2768
/// MHz that is 0 pages, with which the C driver cannot start (its
/// buffers of 0 bytes are not allocated), so its listed 1 and 2 MHz never
/// run; this driver takes one page a channel there (see the module
/// documentation of [`super`]).
pub fn buf_size(superspeed: bool, samplerate: u64, channels: u32) -> u32 {
    let max = if superspeed { MAX_BUF_SS } else { MAX_BUF_HS };
    let typical = samplerate * u64::from(channels) / 8 / (1000 / 10);
    let unit = 4096 * u64::from(channels);
    let floor = max.min(typical) / unit * unit;
    floor.max(unit) as u32
}

/// `conf_compute_sample_prepend()`: the samples kept from before the
/// trigger, the capture ratio's share of the limit, at most 90 % (10 %
/// streaming) of what the memory holds for the channels.
pub fn prepend(depth: u64, capture_ratio: u64, limit: u64, channels: u32, streaming: bool) -> u32 {
    // `buf_depth` is a `uint32_t` parameter in C.
    let depth = depth as u32;
    let max = depth.checked_div(channels).map_or(0, |d| u64::from(d) / 1024 * 1024);
    let percent = if streaming { 10 } else { 90 };
    let tp = capture_ratio.wrapping_mul(limit) / 100;
    (max * percent / 100).min(tp) as u32
}

/// The trigger masks (`struct trigger_config`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Masks {
    pub low: u32,
    pub high: u32,
    pub rising: u32,
    pub falling: u32,
}

impl Masks {
    /// No channel triggers.
    pub fn is_empty(&self) -> bool {
        self.low | self.high | self.rising | self.falling == 0
    }
}

/// `cap_data_init()`'s sample width: the bytes up to the highest enabled
/// channel.
pub fn sample_width(mask: u32) -> usize {
    match 32 - mask.leading_zeros() {
        0..=8 => 1,
        9..=16 => 2,
        17..=24 => 3,
        _ => 4,
    }
}

/// `xfer_sample_transpose()`: frames of 64 samples, one word of 64 bits
/// per channel of `mask` in order, made into samples of `width` bytes, bit
/// `c` being channel `c`. `src` holds whole frames.
pub fn transpose(src: &[u8], mask: u32, width: usize, out: &mut Vec<u8>) {
    let channels: Vec<u32> = (0..32).filter(|c| mask >> c & 1 == 1).collect();
    let frame = channels.len() * 8;
    if frame == 0 {
        return;
    }
    let base = out.len();
    out.resize(base + src.len() / frame * 64 * width, 0);
    for (f, chunk) in src.chunks_exact(frame).enumerate() {
        let samples = &mut out[base + f * 64 * width..base + (f + 1) * 64 * width];
        for (stripe, &c) in chunk.as_chunks::<8>().0.iter().zip(&channels) {
            let mut w = u64::from_le_bytes(*stripe);
            let (byte, bit) = (c as usize / 8, c % 8);
            let mut k = 0;
            while w != 0 {
                if w & 1 == 1 {
                    samples[k * width + byte] |= 1 << bit;
                }
                w >>= 1;
                k += 1;
            }
        }
    }
}

/// What `ep0_get_trigger_status()` reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TriggerStatus {
    pub sample_offset: u64,
    pub activated: u32,
    pub pos_real: u32,
}

/// The registers a capture's setup writes, in `px_logic_send_config()`'s
/// order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub threshold: f64,
    pub streaming: bool,
    pub filter: bool,
    pub buf_size: u32,
    pub limit: u64,
    pub ext_slope: u32,
    pub clk_conf: u32,
    pub clk_div: u32,
    pub mask: u32,
    pub prepend: u32,
    pub trigger: Masks,
}

impl Setup {
    /// The writes, in order.
    pub fn writes(&self) -> Vec<(u32, u32)> {
        let (vp, vd) = compute_vref(self.threshold);
        let mode = MODE_INIT | MODE_INIT2 | if self.streaming { MODE_STREAMING } else { 0 };
        let run = (mode & !(MODE_INIT | MODE_INIT2)) | if self.filter { MODE_FILTER_EN } else { 0 };
        vec![
            (REG_PWM_VREF_PERIOD, vp),
            (REG_PWM_VREF_DUTY, vd),
            (REG_CHANNEL_EN, 0),
            (REG_MODE, mode),
            (REG_MODE, mode | MODE_UNK_4),
            (REG_MODE, mode),
            (REG_STOP, 0xffff_ffff),
            (REG_SAMPLE_BUFFER_SIZE, self.buf_size),
            (REG_XFER_BUFFER_SIZE, self.buf_size),
            (REG_NUM_SAMPLES_LO, self.limit as u32),
            (REG_NUM_SAMPLES_HI, (self.limit >> 32) as u32),
            (REG_TRIG_EXT_MODE, self.ext_slope),
            (REG_TRIG_OUT_EN, 1),
            (REG_CLK_CONF, self.clk_conf),
            (REG_CLK_DIV, self.clk_div),
            (REG_ENABLED_NUM_CH, self.mask.count_ones()),
            (REG_SAMPLER_RESET, 0),
            (REG_TRIG_POINT, self.prepend),
            (REG_TRIG_LOW, self.trigger.low),
            (REG_TRIG_HIGH, self.trigger.high),
            (REG_TRIG_RISING, self.trigger.rising),
            (REG_TRIG_FALLING, self.trigger.falling),
            (REG_CHANNEL_EN, self.mask),
            (REG_MODE, run),
        ]
    }
}

/// The settings `px_logic_receive_config()` reads from the analyzer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Received {
    pub samplerate: u64,
    pub invert_clock: bool,
    pub limit: u64,
    pub streaming: bool,
    pub filter: bool,
    /// `(enabled, frequency, duty 0 to 1)` of each PWM.
    pub pwm: [(bool, f64, f64); 2],
    /// `TRIG_EXT_MODE`, when it is a slope the driver knows.
    pub ext_slope: Option<u32>,
}

/// How an MCU image upload ended ([`Link::program_mcu`]).
#[derive(Debug)]
pub enum McuUpload {
    /// The device took the whole image.
    Whole,
    /// The transfer ended before the device took the whole image: `sent`
    /// of `total` bytes went out (`None`: an unknown part, which libusb's
    /// backend does not count on a timeout), with `error`.
    Partial { sent: Option<usize>, total: usize, error: Error },
}

/// The registers and the firmware memory of an open analyzer.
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

    /// `reg_ep_trx()`: a request out and its answer in, with the C
    /// driver's messages.
    fn trx(&mut self, req: [u8; 16]) -> Result<[u8; 16]> {
        let sent = self.t.bulk_out(EP_REG_OUT, &req, REQ_TIMEOUT).inspect_err(|e| {
            log::error!(
                target: LOG_TARGET,
                "Failed to transmit data to EP_REG: {}.",
                libusb_error_name(e)
            );
        })?;
        if sent != req.len() {
            log::error!(
                target: LOG_TARGET,
                "Incomplete data transmitted to EP_REG: expecting {}B, actually sent {sent}B.",
                req.len()
            );
            return Err(Error::device("a short register request"));
        }
        let answer = self.t.bulk_in(EP_REG_IN, 16, REQ_TIMEOUT).inspect_err(|e| {
            log::error!(
                target: LOG_TARGET,
                "Failed to receive data from EP_REG: {}.",
                libusb_error_name(e)
            );
        })?;
        let Ok(answer) = <[u8; 16]>::try_from(answer.as_slice()) else {
            log::error!(
                target: LOG_TARGET,
                "Incomplete data received from EP_REG: expecting 16B, actually got {}B.",
                answer.len()
            );
            return Err(Error::device(format!("a register answer of {} bytes", answer.len())));
        };
        Ok(answer)
    }

    fn request(key: u32, address: u32, value: u32) -> [u8; 16] {
        let mut r = [0u8; 16];
        for (i, w) in [key, PACKET_LEN, address, value].into_iter().enumerate() {
            r[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        r
    }

    /// `read_reg_raw()`.
    pub fn read_reg(&mut self, address: u32) -> Result<u32> {
        let a = self.trx(Self::request(KEY_READ, address, 0)).inspect_err(|_| {
            log::error!(target: LOG_TARGET, "Failed to read register at {address:#x}.");
        })?;
        let v = u32::from_le_bytes([a[12], a[13], a[14], a[15]]);
        log::trace!(target: LOG_TARGET, "reg {address:#06x} => {v:#010x}");
        Ok(v)
    }

    /// `write_reg_raw()`.
    pub fn write_reg(&mut self, address: u32, value: u32) -> Result<()> {
        log::trace!(target: LOG_TARGET, "reg {address:#06x} <= {value:#010x}");
        let a = self.trx(Self::request(KEY_WRITE, address, value)).inspect_err(|_| {
            log::error!(
                target: LOG_TARGET,
                "Failed to write {value:#010x} to register at {address:#x}."
            );
        })?;
        if u32::from_le_bytes([a[12], a[13], a[14], a[15]]) != WRITE_ACK {
            log::error!(
                target: LOG_TARGET,
                "Device did not acknowledge write {value:#010x} to register at {address:#x}."
            );
            return Err(Error::device(format!(
                "the write of register {address:#06x} was not acknowledged"
            )));
        }
        Ok(())
    }

    /// The MCU's restart (`px_logic_probe_mcu()`'s last write): sent, and
    /// its answer, which does not come, read for nothing.
    pub fn reset_mcu(&mut self) {
        let _ = self.write_reg(REG_MCU_RESET, 0);
    }

    /// `fwram_program()`'s first half: the window, and the image padded
    /// with `fill` to whole pages (one more when whole already) or
    /// `erase` bytes.
    fn fwram_window(
        &mut self,
        image: &[u8],
        bank: u32,
        address: u32,
        erase: usize,
    ) -> Result<Vec<u8>> {
        let size = (image.len() / 4096 + 1) * 4096;
        let size = size.max(erase);
        self.write_reg(REG_FWRAM_WRITE_START, address)?;
        self.write_reg(REG_FWRAM_WRITE_END, size as u32)?;
        self.write_reg(REG_FWRAM_WRITE_BANK, bank)?;
        let mut data = image.to_vec();
        data.resize(size, if erase == 0 { 0x00 } else { 0xff });
        Ok(data)
    }

    /// `fwram_program()`'s second half: the padded image, after a clear
    /// of the endpoint's halt. The bytes the device took, fewer than
    /// `data.len()` only when the transfer timed out on a backend that
    /// counts them (nusb); libusb's gives [`Error::Timeout`] and no count.
    fn fwram_send(&mut self, data: &[u8], timeout: Duration) -> Result<usize> {
        let _ = self.t.clear_halt(EP_FWRAM);
        let sent = self.t.bulk_out(EP_FWRAM, data, timeout).inspect_err(|e| {
            log::error!(
                target: LOG_TARGET,
                "Failed to transmit data to EP_FIFO_FWRAM: {}.",
                libusb_error_name(e)
            );
        })?;
        if sent != data.len() {
            log::error!(
                target: LOG_TARGET,
                "Incomplete data transmitted to EP_FIFO_FWRAM: expecting {}B, actually sent {sent}B.",
                data.len()
            );
        }
        Ok(sent)
    }

    /// `mcu_program()`, with [`MCU_PROGRAM_TIMEOUT`]. The device taking
    /// the whole image is a success, whatever it answers after. A failed
    /// write of the window is an error: nothing went out. Once the image
    /// is on its way, a timeout or any other failure of the transfer is
    /// [`McuUpload::Partial`], as the flash may hold a part of it.
    pub fn program_mcu(&mut self, image: &[u8]) -> Result<McuUpload> {
        log::info!(target: LOG_TARGET, "Uploading MCU firmware file '{MCU_FW_NAME}'");
        let data = self.fwram_window(
            image,
            FWRAM_MCU_PROG_FLASH,
            FWRAM_ADDR_MCU_USER,
            FWRAM_SIZE_MCU_USER,
        )?;
        let total = data.len();
        Ok(match self.fwram_send(&data, MCU_PROGRAM_TIMEOUT) {
            Ok(sent) if sent == total => McuUpload::Whole,
            Ok(sent) => McuUpload::Partial { sent: Some(sent), total, error: Error::Timeout },
            Err(error) => McuUpload::Partial { sent: None, total, error },
        })
    }

    /// `fpga_program()`.
    pub fn program_fpga(&mut self, name: &str, image: &[u8]) -> Result<()> {
        log::info!(target: LOG_TARGET, "Uploading FPGA bitstream file '{name}'");
        let data = self.fwram_window(image, FWRAM_FPGA_CFGRAM, 0, 0)?;
        if self.fwram_send(&data, REQ_TIMEOUT)? != data.len() {
            return Err(Error::device("a short firmware upload"));
        }
        Ok(())
    }

    /// `fpga_reg_sanity_check()`: whether the FPGA's registers read as a
    /// running bitstream's. A failed read is a no.
    pub fn fpga_sane(&mut self) -> bool {
        let Ok(clk) = self.read_reg(REG_CLK_CONF) else { return false };
        if clk & !(CLK_CONF_SELECT | CLK_CONF_EDGE) != 0 {
            return false;
        }
        let Ok(div) = self.read_reg(REG_CLK_DIV) else { return false };
        if div > 99 {
            return false;
        }
        self.read_reg(REG_STOP).is_ok_and(|s| s == 0)
    }

    /// `px_logic_receive_config()`.
    pub fn receive_config(&mut self) -> Result<Received> {
        let mut r = [0u32; 12];
        for (v, a) in r.iter_mut().zip([
            REG_CLK_CONF,
            REG_CLK_DIV,
            REG_NUM_SAMPLES_LO,
            REG_NUM_SAMPLES_HI,
            REG_MODE,
            REG_PWM0_CONF,
            REG_PWM0_PERIOD,
            REG_PWM0_DUTY,
            REG_PWM1_CONF,
            REG_PWM1_PERIOD,
            REG_PWM1_DUTY,
            REG_TRIG_EXT_MODE,
        ]) {
            *v = self.read_reg(a)?;
        }
        let [clk, div, lo, hi, mode, c0, p0, d0, c1, p1, d1, ext] = r;
        log::info!(
            target: LOG_TARGET,
            "Clock configuration on device: CLK_CONF = {clk:#010x}, CLK_DIV = {div:#010x}"
        );
        let pwm = |conf: u32, period: u32, duty: u32| {
            // `pwm0_period + 1` is 32-bit arithmetic in C.
            let n = f64::from(period.wrapping_add(1));
            (conf & 1 == 1, FPGA_F_PWM / n, f64::from(duty) / n)
        };
        log::info!(target: LOG_TARGET, "Mode configuration on device: {mode:#010x}");
        Ok(Received {
            samplerate: samplerate_of(clk, div),
            invert_clock: clk & CLK_CONF_EDGE != 0,
            limit: u64::from(lo) | u64::from(hi) << 32,
            streaming: mode & MODE_STREAMING != 0,
            filter: mode & MODE_FILTER_EN != 0,
            pwm: [pwm(c0, p0, d0), pwm(c1, p1, d1)],
            ext_slope: (ext < TRIGGER_SLOPES.len() as u32).then_some(ext),
        })
    }

    /// `px_logic_send_config_pwm()`: the output off, its period and duty,
    /// and on again when it is enabled.
    pub fn send_pwm(&mut self, index: usize, enabled: bool, period: u32, duty: u32) -> Result<()> {
        let (conf, p, d) = [
            (REG_PWM0_CONF, REG_PWM0_PERIOD, REG_PWM0_DUTY),
            (REG_PWM1_CONF, REG_PWM1_PERIOD, REG_PWM1_DUTY),
        ][index];
        self.write_reg(conf, 0)?;
        self.write_reg(p, period)?;
        self.write_reg(d, duty)?;
        if enabled {
            self.write_reg(conf, 1)?;
        }
        Ok(())
    }

    /// `ep0_get_trigger_status()`.
    pub fn trigger_status(&mut self) -> Result<TriggerStatus> {
        // The direction bit is `control_in`'s.
        let req = ControlRequest::vendor(REQ_TRIGGER_STATUS, 0, 0);
        let d = self.t.control_in(req, 16, TRIGGER_STATUS_TIMEOUT).inspect_err(|e| {
            log::error!(
                target: LOG_TARGET,
                "Unable to get trigger status: {}.",
                libusb_error_name(e)
            );
        })?;
        let mut b = [0u8; 16];
        let n = d.len().min(16);
        b[..n].copy_from_slice(&d[..n]);
        Ok(TriggerStatus {
            sample_offset: u64::from_le_bytes(b[..8].try_into().expect("8 bytes")),
            activated: u32::from_le_bytes(b[8..12].try_into().expect("4 bytes")),
            pos_real: u32::from_le_bytes(b[12..].try_into().expect("4 bytes")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_follow_the_c_table() {
        assert_eq!(sampler_clock(10_000_000, false), Ok((7, 9)));
        assert_eq!(sampler_clock(1_000_000, true), Ok((7 | 8, 99)));
        assert_eq!(sampler_clock(125_000_000, false), Ok((3, 0)));
        assert_eq!(sampler_clock(1_000_000_000, false), Ok((0, 0)));
        // 100 MHz is a base clock and the undivided 100 MHz both: the
        // divider path is under 100 MHz only.
        assert_eq!(sampler_clock(100_000_000, false), Ok((7, 0)));
        assert_eq!(sampler_clock(3_125_000, false), Ok((7, 31)));
        assert!(sampler_clock(3_000_000, false).unwrap_err().contains("divider value"));
        assert!(sampler_clock(300_000_000, false).unwrap_err().contains("clock config"));
        assert!(sampler_clock(0, false).is_err());
        for r in SAMPLERATES {
            let (c, d) = sampler_clock(r, false).unwrap();
            assert_eq!(samplerate_of(c, d), r, "{r}");
        }
        assert_eq!(samplerate_of(7, 7), 125_000_000);
        assert_eq!(samplerate_of(0, 1), 125_000_000);
    }

    #[test]
    fn buffer_sizes() {
        // 10 ms at 10 MHz of 4 channels, in pages of 4 channels.
        assert_eq!(buf_size(false, 10_000_000, 4), 49_152);
        // The link's 600000 bytes, in pages of 16 and 32 channels.
        assert_eq!(buf_size(false, 1_000_000_000, 16), 589_824);
        assert_eq!(buf_size(false, 1_000_000_000, 32), 524_288);
        assert_eq!(buf_size(true, 1_000_000_000, 32), 4 << 20);
        // Under 3.2768 MHz the C driver's is 0 pages.
        assert_eq!(buf_size(false, 2_000_000, 8), 4096 * 8);
    }

    #[test]
    fn prepend_is_held_to_the_memory() {
        assert_eq!(prepend(4_000_000_000, 0, 1000, 4, false), 0);
        assert_eq!(prepend(4_000_000_000, 50, 1000, 4, false), 500);
        // 90 % of a memory of 4 Gbit over 32 channels, in 1024s.
        let max = 4_000_000_000u64 / 32 / 1024 * 1024;
        assert_eq!(prepend(4_000_000_000, 100, 1 << 40, 32, false), (max * 90 / 100) as u32);
        assert_eq!(prepend(4_000_000_000, 100, 1 << 40, 32, true), (max * 10 / 100) as u32);
        assert_eq!(prepend(1_000_000_000, 100, 1000, 0, false), 0);
    }

    #[test]
    fn pwm_registers() {
        assert_eq!(compute_pwm(FPGA_F_PWM, 1000.0, 0.25), Some((124_999, 31_250)));
        assert_eq!(compute_pwm(FPGA_F_PWM, 0.0, 0.5), None);
        // Over the clock the period rounds to 0 and wraps.
        assert_eq!(compute_pwm(FPGA_F_PWM, 1e9, 0.5), Some((u32::MAX, 0)));
        assert_eq!(compute_vref(2.0), (11_999, 3_599));
        assert_eq!(compute_vref(VREF_REACH).1, 12_000);
    }

    #[test]
    fn widths() {
        assert_eq!(sample_width(0), 1);
        assert_eq!(sample_width(0x80), 1);
        assert_eq!(sample_width(0x100), 2);
        assert_eq!(sample_width(1 << 16), 3);
        assert_eq!(sample_width(1 << 31), 4);
    }

    #[test]
    fn transpose_matches_the_stripes() {
        // Channels 0 and 9: the first toggling, the second high from
        // sample 32 on.
        let mut src = Vec::new();
        src.extend_from_slice(&0xaaaa_aaaa_aaaa_aaaau64.to_le_bytes());
        src.extend_from_slice(&0xffff_ffff_0000_0000u64.to_le_bytes());
        let mut out = Vec::new();
        transpose(&src, 1 | 1 << 9, 2, &mut out);
        assert_eq!(out.len(), 128);
        assert_eq!(&out[..4], &[0, 0, 1, 0]);
        assert_eq!(&out[64..68], &[0, 2, 1, 2]);
    }

    #[test]
    fn setup_writes_in_the_c_order() {
        let s = Setup {
            threshold: 2.0,
            streaming: true,
            filter: true,
            buf_size: 49_152,
            limit: 1 << 33 | 5,
            ext_slope: 2,
            clk_conf: 7,
            clk_div: 9,
            mask: 0xf,
            prepend: 7,
            trigger: Masks { low: 1, high: 2, rising: 4, falling: 8 },
        };
        let w = s.writes();
        assert_eq!(w.len(), 24);
        assert_eq!(w[3], (REG_MODE, 0x7));
        assert_eq!(w[4], (REG_MODE, 0x17));
        assert_eq!(w[9], (REG_NUM_SAMPLES_LO, 5));
        assert_eq!(w[10], (REG_NUM_SAMPLES_HI, 2));
        assert_eq!(w[15], (REG_ENABLED_NUM_CH, 4));
        assert_eq!(w[23], (REG_MODE, MODE_STREAMING | MODE_FILTER_EN));
    }

    #[test]
    fn mcu_images_are_told_apart() {
        let known = [
            (sha256_hex(b"wanted").leak() as &str, MCU_FW_VERSION),
            (sha256_hex(b"old").leak() as &str, 0x5690_0027),
        ];
        assert_eq!(check_mcu_image(b"wanted", &known), McuImage::Wanted);
        assert_eq!(check_mcu_image(b"old", &known), McuImage::Other(0x5690_0027));
        assert_eq!(check_mcu_image(b"other", &known), McuImage::Unknown);
        assert_eq!(MCU_IMAGES.iter().filter(|(_, v)| *v == MCU_FW_VERSION).count(), 1);
    }
}
