// Copyright (C) 2026 Miguel Angel Ajo Pelayo <miguelangel@ajo.es>
// SPDX-License-Identifier: GPL-3.0-or-later OR Apache-2.0

//! The PX Logic logic analyzers (Logic 32, Logic 16 Pro, Logic 16 Plus,
//! Logic 16 Base) as the `px-logic` driver of sigrok pull request 284 sees
//! them.
//!
//! The facts below are taken from that C driver (`api.c` and `protocol.c`
//! of `dogtopus/libsigrok`, branch `px-logic`, at `68aca15f`, which
//! `oxrok/libsigrok` carries), from its author dogtopus's protocol notes
//! (`dogtopus/pxlogic`, `index.md`, with the descriptors of a Logic 32 in
//! `lsusb.hs.txt`) and from the vendor's own driver
//! (`PXLogic/PXView`, `libsigrok/hardware/pxlogic/pxlogic.c` and
//! `pxlogic.h`, at `8be58dea`). No analyzer or recording was at hand, so
//! the model has never been held against a real device. What no source
//! pins down is marked "assumed" (the model's choice) or "invented"
//! (made-up content).
//!
//! **The device**: a WCH CH569 in front of an FPGA, `16c0:05dc` (the
//! shared libusb id) with manufacturer string `PX`, or `1a86:5237` (the
//! ids of older MCU firmware). Device class `ff`, subclass `80`, protocol
//! `55`, `bcdDevice` 11.00, one configuration of two interfaces with
//! bulk endpoints of 512 bytes: 1 IN and OUT (registers), 2 IN and OUT
//! (samples), 3 IN and OUT (firmware RAM) on interface 0, 4 to 7 on
//! interface 1, which no driver uses (all from the Logic 32's `lsusb`).
//! The strings are `PX`, `PX USB2.0 Logic 32` and the serial number (the
//! Logic 16 kinds' product strings are assumed). `model=32|16pro|16plus|
//! 16base` picks the variant the device reports (Logic 32 by default),
//! `variant=N` any value of that register, `ids=old` the older ids,
//! `manufacturer=TEXT` and `serial=TEXT` the strings. The emulator
//! attaches at high speed only, where the driver warns and holds its
//! transfers to 600000 bytes.
//!
//! **Registers** are 32 bits, a request of 16 bytes on endpoint 1 OUT and
//! its answer of 16 on endpoint 1 IN, little endian words: `fefe0001`
//! (read) or `fefe0000` (write), the length `8`, the address, the value.
//! The answer repeats the request with the value read, or `fefefefe` for
//! a write. Addresses under `2000` are the FPGA's, from `2000` the MCU's.
//! Reads of an FPGA register while no bitstream runs answer `ffffffff`
//! (assumed: what the driver's sanity check takes for no bitstream).
//!
//! **Firmware**: `MCU_FW_VERSION` (`2034`) holds the MCU firmware's
//! version; the driver wants `56900028` (`mcu=HEX` sets it at the attach,
//! that by default). A firmware upload writes `FWRAM_WRITE_START`, `_END`
//! (the length, as the C driver writes it; the vendor's driver writes
//! start plus length, the same for the FPGA at 0, and sends the MCU's
//! image three times over to `30000`, which the model does not take) and
//! `_BANK`, then sends the image on endpoint 3 OUT: bank 0 at
//! `c000` for the MCU, 48 KiB padded with `ff`, bank 4 at 0 for the FPGA,
//! padded with zeros to whole pages (one more page when the size is
//! already whole, the driver's `ALIGN_4K`), stage 1 and then stage 2. The
//! model checks each image against the emulator's stand-in of its file
//! byte for byte. A write of `MCU_RESET` (`2030`) is not answered: the
//! MCU restarts, with the uploaded firmware's version (`flashes-to=HEX`,
//! `56900028` by default) if one was uploaded whole, and the device
//! leaves the bus and comes back on the new firmware's ids, `16c0:05dc`
//! (assumed for an analyzer that had the older ids). An MCU reset leaves
//! the FPGA running its bitstream but out of step with the MCU (the
//! author's notes), so a capture without a new bitstream is flagged. The
//! FPGA has no bitstream at the attach (`fpga=1` gives it one); once stage
//! 2 is in, its registers read 0 (assumed), so a sample rate of 1 GHz.
//! `reg=ADDRESS:VALUE` (hex, repeatable) is a register's value at the
//! attach, what an earlier capture left there.
//!
//! **A capture**: the driver writes `STOP` `ffffffff`, the settings and
//! `SAMPLER_RESET`, then `STOP` 0, and polls vendor request `b0` (16
//! bytes: the samples taken so far as 64 bits, the channels that fired
//! and the trigger's place, `pos_real`) until `pos_real` is not 0, then
//! reads the samples from endpoint 2 IN. The model looks for the trigger
//! in its own samples when the capture is armed: the first sample from
//! `TRIG_POINT` on where every level of `TRIG_LOW` and `TRIG_HIGH`
//! holds and every edge of `TRIG_RISING` and `TRIG_FALLING` happens (both
//! is either edge; an edge needs a sample before it, so the first sample
//! tried is 1), or where the external input `TI` meets
//! `TRIG_EXT_MODE`; the input is low (`ti=1` makes it high) and never
//! changes, so its edges never come. With no condition the trigger is at
//! `TRIG_POINT`. The samples start `TRIG_POINT` samples before it, and
//! `pos_real` is `TRIG_POINT` + 1 (assumed: the samples up to and with the
//! trigger's; at the driver's default capture ratio of 0 a place counted
//! from 0 would be 0, which the driver waits past for ever, and its
//! author's captures end). A trigger the model finds in no sample under
//! 2^20 never fires. `trigger-polls=N` holds a found trigger back for N
//! polls.
//!
//! The samples are a counter (invented): sample `s` has bit `c` of `s`
//! on channel `c` for the low 16 channels, and that bit xor the inverse of
//! bit `c - 16` on the upper 16. They come in frames of 64 samples, one
//! 64 bit little endian word a channel for the enabled channels in
//! order, bit `k` being sample `k` of the frame (the author's notes and the
//! `DSLogic` format). The analyzer sends `NUM_SAMPLES` samples rounded up to
//! whole frames, in pieces of `XFER_BUFFER_SIZE` bytes, then nothing
//! (assumed: the driver writes the sample count there; the vendor's
//! driver writes bytes, `limit_samples * ch_num / 8` plus one transfer, and
//! calls it `limit_samples2Byte`, under which a capture of more than 8
//! channels would end before the driver's count. The author's captures on
//! a Logic 32 end, so the model takes the driver's reading. With 0 it
//! sends until stopped.)
//!
//! **Pedantic checks**: a register request that is not 16 bytes of the
//! form above, a request before the answer to the one before was read,
//! a register the driver has no path to, a write to an FPGA register with
//! no bitstream; an upload with its window unwritten, of a length other
//! than `FWRAM_WRITE_END`, to another bank or address, not the stand-in
//! with its padding, or stage 2 before stage 1; a capture armed with no
//! bitstream or with the FPGA out of step with the MCU, while one runs,
//! without `STOP` `ffffffff` first, with no `SAMPLER_RESET` after the
//! settings, with the setting bits of `MODE` still set, with a transfer
//! size of 0, not equal in both registers or not whole pages and frames,
//! with `ENABLED_NUM_CH` other than the channels in `CHANNEL_EN`; a
//! channel or trigger bit past the analyzer's channels, a trigger on a
//! channel not enabled, an external mode over 5, reserved bits of
//! `CLK_CONF`, a divider with a base clock other than 100 MHz; a sample
//! transfer shorter than `XFER_BUFFER_SIZE`; a vendor request other than
//! `b0`; transfers on endpoints the driver does not use.
//!
//! What the driver may send and the model does not flag, as a real device
//! could not refuse it: a rate over the variant's highest (the driver
//! does not hold it to the variant), a threshold duty over its period (a
//! threshold over 6.6 V, which the driver takes though it lists up to 6),
//! a level both low and high (a trigger of two stages, which the driver
//! merges into one; that trigger never fires), a PWM duty over its period
//! or a period that wrapped below 0 (a huge frequency).
//!
//! **Faults**, all off by default: `mcu-late=MS` NAKs the MCU image for
//! MS ms from its first offer and then takes it whole (assumed: an MCU
//! that writes its flash before it takes more; nothing says how long a
//! real one takes); over the driver's timeout, the host gives up and,
//! as vusb completes an OUT transfer it unlinks with no bytes, counts
//! none sent (a host controller would count what the device took).
//! `mcu-takes=N` takes the first N bytes of the MCU image and ends the
//! transfer there, short (an emulation artifact: a device cannot end an
//! OUT transfer, the host's timeout would; what the host counts is the
//! same). A restart after a part of the image leaves the MCU on the
//! version it had (assumed: whether a real MCU then runs its old
//! firmware, a broken one or none, no source says). `stall-reg=HEX` STALLs every request
//! for that register on endpoint 1 OUT, `mute-reg=HEX` answers none,
//! `nack-reg=HEX` answers a write of it without `fefefefe` (a STALL that
//! comes once for each request is an emulation artifact: a real one halts
//! the endpoint until it is cleared), `fpga-late=N`
//! has the first N sanity reads of `CLK_CONF` after a bitstream answer as
//! with none, `stall-status=N` STALLs the first N trigger polls of each
//! capture, `stall-in=N` STALLs the Nth sample transfer, `ragged=N` cuts
//! 8 bytes off the Nth, so that it holds no whole frame.

use crate::descriptor::{self, DeviceDescriptor};
use crate::model::{Descriptors, DeviceModel, Reply, Setup, Speed, Violations};
use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

/// The model name.
pub const NAME: &str = "px-logic";
/// What `oxrok-emu list` says about it.
pub const ABOUT: &str = "PX Logic 32 and 16 logic analyzers (16c0:05dc, registers over bulk, MCU firmware \
                         and FPGA bitstream uploads); model=32|16pro|16plus|16base, variant=N, ids=old, \
                         manufacturer=TEXT, serial=TEXT, mcu=HEX, flashes-to=HEX, fpga=0|1, reg=HEX:HEX, ti=0|1, \
                         trigger-polls=N; faults: mcu-late=MS, mcu-takes=N, stall-reg=HEX, mute-reg=HEX, \
                         nack-reg=HEX, fpga-late=N, stall-status=N, stall-in=N, ragged=N";

/// The ids of current MCU firmware, the shared libusb id.
pub const VID: u16 = 0x16c0;
/// See [`VID`].
pub const PID: u16 = 0x05dc;
/// The ids of older MCU firmware.
pub const OLD_VID: u16 = 0x1a86;
/// See [`OLD_VID`].
pub const OLD_PID: u16 = 0x5237;
/// The MCU firmware version the driver wants (`MCU_FW_VERSION`).
pub const MCU_FW_VERSION: u32 = 0x5690_0028;
/// A serial number (invented).
pub const SERIAL: &str = "PX32A0000001";
/// Data over this is logged as its digest: uploads and samples.
pub const DIGEST_ABOVE: usize = 64;

/// The firmware stand-ins the model checks, with the sizes of the
/// vendor's files (`SCI_LOGIC.bin`, `hspi_ddr_RST.bin`, `hspi_ddr.bin`).
pub const MCU_FW: (&str, usize) = ("px-logic-mcu.fw", 25_804);
/// See [`MCU_FW`].
pub const FPGA_STAGE1: (&str, usize) = ("px-logic-fpga-stage1.fw", 763_724);
/// See [`MCU_FW`].
pub const FPGA_STAGE2: (&str, usize) = ("px-logic-fpga-stage2.fw", 763_724);

const EP_REG: u8 = 1;
const EP_SAMPLES: u8 = 2;
const EP_FWRAM: u8 = 3;
const PACKET: u16 = 512;
const REQ_TRIGGER_STATUS: u8 = 0xb0;
const KEY_READ: u32 = 0xfefe_0001;
const KEY_WRITE: u32 = 0xfefe_0000;
const WRITE_ACK: u32 = 0xfefe_fefe;

const REG_MODE: u32 = 0x0000;
const REG_PWM_VREF_PERIOD: u32 = 0x0004;
const REG_PWM_VREF_DUTY: u32 = 0x0008;
const REG_CHANNEL_EN: u32 = 0x0010;
const REG_CLK_CONF: u32 = 0x0014;
const REG_CLK_DIV: u32 = 0x0018;
const REG_SAMPLE_BUFFER_SIZE: u32 = 0x001c;
const REG_STOP: u32 = 0x0020;
const REG_TRIG_LOW: u32 = 0x0024;
const REG_TRIG_HIGH: u32 = 0x0028;
const REG_TRIG_RISING: u32 = 0x002c;
const REG_TRIG_FALLING: u32 = 0x0030;
const REG_TRIG_EXT_MODE: u32 = 0x003c;
const REG_PWM0_CONF: u32 = 0x0040;
const REG_PWM0_PERIOD: u32 = 0x0044;
const REG_PWM0_DUTY: u32 = 0x0048;
const REG_PWM1_CONF: u32 = 0x004c;
const REG_PWM1_PERIOD: u32 = 0x0050;
const REG_PWM1_DUTY: u32 = 0x0054;
const REG_TRIG_OUT_EN: u32 = 0x0058;
const REG_XFER_BUFFER_SIZE: u32 = 0x2008;
const REG_FWRAM_WRITE_START: u32 = 0x2018;
const REG_FWRAM_WRITE_END: u32 = 0x201c;
const REG_FWRAM_WRITE_BANK: u32 = 0x2020;
const REG_NUM_SAMPLES_LO: u32 = 0x2024;
const REG_NUM_SAMPLES_HI: u32 = 0x2028;
const REG_SAMPLER_RESET: u32 = 0x202c;
const REG_MCU_RESET: u32 = 0x2030;
const REG_MCU_FW_VERSION: u32 = 0x2034;
const REG_ENABLED_NUM_CH: u32 = 0x204c;
const REG_TRIG_POINT: u32 = 0x2050;
const REG_DEV_VARIANT: u32 = 0x2058;

/// The registers the driver reads.
const READ: &[u32] = &[
    REG_MODE,
    REG_CLK_CONF,
    REG_CLK_DIV,
    REG_STOP,
    REG_TRIG_EXT_MODE,
    REG_PWM0_CONF,
    REG_PWM0_PERIOD,
    REG_PWM0_DUTY,
    REG_PWM1_CONF,
    REG_PWM1_PERIOD,
    REG_PWM1_DUTY,
    REG_NUM_SAMPLES_LO,
    REG_NUM_SAMPLES_HI,
    REG_MCU_FW_VERSION,
    REG_DEV_VARIANT,
];
/// The registers the driver writes.
const WRITTEN: &[u32] = &[
    REG_MODE,
    REG_PWM_VREF_PERIOD,
    REG_PWM_VREF_DUTY,
    REG_CHANNEL_EN,
    REG_CLK_CONF,
    REG_CLK_DIV,
    REG_SAMPLE_BUFFER_SIZE,
    REG_STOP,
    REG_TRIG_LOW,
    REG_TRIG_HIGH,
    REG_TRIG_RISING,
    REG_TRIG_FALLING,
    REG_TRIG_EXT_MODE,
    REG_PWM0_CONF,
    REG_PWM0_PERIOD,
    REG_PWM0_DUTY,
    REG_PWM1_CONF,
    REG_PWM1_PERIOD,
    REG_PWM1_DUTY,
    REG_TRIG_OUT_EN,
    REG_XFER_BUFFER_SIZE,
    REG_FWRAM_WRITE_START,
    REG_FWRAM_WRITE_END,
    REG_FWRAM_WRITE_BANK,
    REG_NUM_SAMPLES_LO,
    REG_NUM_SAMPLES_HI,
    REG_SAMPLER_RESET,
    REG_MCU_RESET,
    REG_ENABLED_NUM_CH,
    REG_TRIG_POINT,
];

const MODE_INIT: u32 = 1 << 0;
const MODE_INIT2: u32 = 1 << 2;
const CLK_SELECT_100MHZ: u32 = 7;
const FWRAM_MCU: u32 = 0;
const FWRAM_FPGA: u32 = 4;
const FWRAM_MCU_ADDR: u32 = 0xc000;
const FWRAM_MCU_SIZE: usize = 0xc000;
const PAGE: usize = 4096;
/// The samples the trigger is looked for in.
const TRIGGER_SEARCH: u64 = 1 << 20;

/// The driver's `ALIGN_4K()`: whole pages, one more when already whole.
pub fn align_4k(size: usize) -> usize {
    (size / PAGE + 1) * PAGE
}

/// The emulator's stand-in of a firmware file (`tools/emu-firmware.sh`):
/// SHA-256(`NAME:0`), SHA-256(`NAME:1`), ... cut to `size`.
pub fn stand_in(name: &str, size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(size + 32);
    let mut i = 0usize;
    while out.len() < size {
        out.extend_from_slice(&Sha256::digest(format!("{name}:{i}").as_bytes()));
        i += 1;
    }
    out.truncate(size);
    out
}

/// The image an upload sends: the file and its padding.
pub fn padded(image: &[u8], size: usize, fill: u8) -> Vec<u8> {
    let mut v = image.to_vec();
    v.resize(size.max(image.len()), fill);
    v
}

/// The channels of sample `s` (invented): the counter on the low 16, the
/// counter xor the inverse of its low half on the upper 16.
pub fn sample(s: u64) -> u32 {
    let s = s as u32;
    s ^ ((!s & 0xffff) << 16)
}

/// `frames` frames of 64 samples from sample `first` on, the stripes of
/// the channels in `mask`.
pub fn frames(first: u64, frames: usize, mask: u32) -> Vec<u8> {
    let channels: Vec<u32> = (0..32).filter(|c| mask >> c & 1 == 1).collect();
    let mut out = Vec::with_capacity(frames * channels.len() * 8);
    let mut values = [0u32; 64];
    for f in 0..frames as u64 {
        for (k, v) in values.iter_mut().enumerate() {
            *v = sample(first + f * 64 + k as u64);
        }
        for &c in &channels {
            let stripe = values.iter().enumerate().fold(0u64, |w, (k, v)| w | u64::from(v >> c & 1) << k);
            out.extend_from_slice(&stripe.to_le_bytes());
        }
    }
    out
}

/// One variant of the analyzer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    /// The option's value.
    pub option: &'static str,
    /// `DEV_VARIANT`.
    pub variant: u32,
    /// The product string.
    pub product: &'static str,
}

/// The variants, by `DEV_VARIANT`.
pub const KINDS: [Kind; 4] = [
    Kind { option: "32", variant: 0, product: "PX USB2.0 Logic 32" },
    Kind { option: "16pro", variant: 1, product: "PX USB2.0 Logic 16" },
    Kind { option: "16plus", variant: 2, product: "PX USB2.0 Logic 16" },
    Kind { option: "16base", variant: 3, product: "PX USB2.0 Logic 16" },
];

/// The FPGA's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fpga {
    Blank,
    /// Stage 1 is in.
    Half,
    Running,
}

/// The window of a firmware upload, as written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Window {
    start: Option<u32>,
    end: Option<u32>,
    bank: Option<u32>,
}

/// A capture armed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Capture {
    mask: u32,
    /// The first sample sent, of the counter.
    first: u64,
    /// The trigger's place reported, 0 for a trigger that never fires.
    pos_real: u32,
    /// The channels that fired it.
    activated: u32,
    /// The sample it fired at.
    at: u64,
    /// Polls still answered with the trigger held back.
    held: u32,
    /// Polls seen.
    polls: u32,
    /// Whether the trigger has been reported.
    fired: bool,
    /// Frames to send, `None` for no end.
    frames: Option<u64>,
    /// Frames sent.
    sent: u64,
    /// Sample transfers offered.
    transfers: u32,
    xfer: usize,
}

/// The emulated analyzer.
#[allow(clippy::struct_excessive_bools)]
pub struct PxLogic {
    descriptors: Descriptors,
    variant: u32,
    old_ids: bool,
    manufacturer: String,
    product: String,
    serial: String,
    flashes_to: u32,
    mcu_late: Option<Duration>,
    mcu_takes: Option<usize>,
    ti: bool,
    trigger_polls: u32,
    stall_reg: Vec<u32>,
    mute_reg: Vec<u32>,
    nack_reg: Vec<u32>,
    fpga_late: u32,
    stall_status: u32,
    stall_in: Option<u32>,
    ragged: Option<u32>,
    standins: [Vec<u8>; 3],
    // State.
    mcu: u32,
    fpga: Fpga,
    /// The MCU restarted since the bitstream went in.
    out_of_step: bool,
    regs: std::collections::BTreeMap<u32, u32>,
    reply: Option<[u8; 16]>,
    window: Window,
    /// The MCU image uploaded whole since the attach.
    mcu_uploaded: bool,
    /// When the MCU image under `mcu-late` was first offered.
    late_since: Option<Instant>,
    late_left: u32,
    /// `STOP` `ffffffff` written, and the settings since.
    setting: Option<Settings>,
    capture: Option<Capture>,
    renumerate: bool,
}

/// What a capture's setup wrote since `STOP` `ffffffff`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Settings {
    sampler_reset: bool,
}

/// The uploads and samples are logged as digests.
pub fn log_rules(_options: &[(String, String)]) -> crate::txlog::Rules {
    crate::txlog::Rules { digest_above: Some(DIGEST_ABOVE), undefined: None }
}

fn hex(k: &str, v: &str) -> Result<u32> {
    u32::from_str_radix(v.trim_start_matches("0x"), 16)
        .map_err(|_| Error::Invalid(format!("{k}={v}: a hexadecimal number")))
}

/// An analyzer from the `-o` options; see the module documentation.
///
/// # Errors
///
/// On an unknown option or a value out of range.
pub fn build(options: &[(String, String)]) -> Result<Box<dyn DeviceModel>> {
    let mut dev = PxLogic::new();
    let mut fpga = false;
    let mut regs = Vec::new();
    for (k, v) in options {
        let number = |min: u32, max: u32| -> Result<u32> {
            v.parse()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| Error::Invalid(format!("{k}={v}: {min} to {max}")))
        };
        let text = || -> Result<String> {
            if v.is_empty() || v.len() > 60 || !v.is_ascii() {
                return Err(Error::Invalid(format!("{k}={v}: ASCII, 1 to 60 bytes")));
            }
            Ok(v.clone())
        };
        match k.as_str() {
            "model" => {
                let kind = KINDS.iter().find(|m| m.option == v).ok_or_else(|| {
                    Error::Invalid(format!("model={v}: 32, 16pro, 16plus or 16base"))
                })?;
                dev.variant = kind.variant;
                kind.product.clone_into(&mut dev.product);
            }
            "variant" => dev.variant = number(0, u32::MAX)?,
            "ids" => match v.as_str() {
                "old" => dev.old_ids = true,
                "new" => dev.old_ids = false,
                _ => return Err(Error::Invalid(format!("ids={v}: old or new"))),
            },
            "manufacturer" => dev.manufacturer = text()?,
            "serial" => dev.serial = text()?,
            "mcu" => dev.mcu = hex(k, v)?,
            "flashes-to" => dev.flashes_to = hex(k, v)?,
            "mcu-late" => dev.mcu_late = Some(Duration::from_millis(number(1, 60_000)?.into())),
            "mcu-takes" => dev.mcu_takes = Some(number(1, FWRAM_MCU_SIZE as u32 - 1)? as usize),
            "fpga" => fpga = number(0, 1)? == 1,
            "reg" => {
                let (a, val) = v
                    .split_once(':')
                    .ok_or_else(|| Error::Invalid(format!("reg={v}: ADDRESS:VALUE in hex")))?;
                regs.push((hex(k, a)?, hex(k, val)?));
            }
            "ti" => dev.ti = number(0, 1)? == 1,
            "trigger-polls" => dev.trigger_polls = number(0, 1000)?,
            "stall-reg" => dev.stall_reg.push(hex(k, v)?),
            "mute-reg" => dev.mute_reg.push(hex(k, v)?),
            "nack-reg" => dev.nack_reg.push(hex(k, v)?),
            "fpga-late" => dev.fpga_late = number(0, 1000)?,
            "stall-status" => dev.stall_status = number(0, 1_000_000)?,
            "stall-in" => dev.stall_in = Some(number(1, 1_000_000)?),
            "ragged" => dev.ragged = Some(number(1, 1_000_000)?),
            other => return Err(Error::Invalid(format!("{NAME} has no option {other}"))),
        }
    }
    if fpga {
        dev.load_bitstream();
    }
    dev.regs.extend(regs);
    dev.descriptors = dev.make_descriptors();
    Ok(Box::new(dev))
}

impl Default for PxLogic {
    fn default() -> Self {
        Self::new()
    }
}

impl PxLogic {
    /// A Logic 32 with current MCU firmware, no bitstream and no fault.
    pub fn new() -> PxLogic {
        let mut dev = PxLogic {
            descriptors: Descriptors {
                speed: Speed::High,
                device: Vec::new(),
                configs: Vec::new(),
                strings: Vec::new(),
            },
            variant: 0,
            old_ids: false,
            manufacturer: "PX".to_owned(),
            product: KINDS[0].product.to_owned(),
            serial: SERIAL.to_owned(),
            flashes_to: MCU_FW_VERSION,
            mcu_late: None,
            mcu_takes: None,
            ti: false,
            trigger_polls: 0,
            stall_reg: Vec::new(),
            mute_reg: Vec::new(),
            nack_reg: Vec::new(),
            fpga_late: 0,
            stall_status: 0,
            stall_in: None,
            ragged: None,
            standins: [
                stand_in(MCU_FW.0, MCU_FW.1),
                stand_in(FPGA_STAGE1.0, FPGA_STAGE1.1),
                stand_in(FPGA_STAGE2.0, FPGA_STAGE2.1),
            ],
            mcu: MCU_FW_VERSION,
            fpga: Fpga::Blank,
            out_of_step: false,
            regs: std::collections::BTreeMap::new(),
            reply: None,
            window: Window::default(),
            mcu_uploaded: false,
            late_since: None,
            late_left: 0,
            setting: None,
            capture: None,
            renumerate: false,
        };
        dev.descriptors = dev.make_descriptors();
        dev
    }

    fn make_descriptors(&self) -> Descriptors {
        let class = [0xff, 0x80, 0x55];
        let mut body = Vec::new();
        body.extend_from_slice(&descriptor::interface(0, 0, 6, class, 0));
        for ep in 1..=3u8 {
            body.extend_from_slice(&descriptor::endpoint(0x80 | ep, 2, PACKET, 0));
            body.extend_from_slice(&descriptor::endpoint(ep, 2, PACKET, 0));
        }
        body.extend_from_slice(&descriptor::interface(1, 0, 8, class, 0));
        for ep in 4..=7u8 {
            body.extend_from_slice(&descriptor::endpoint(0x80 | ep, 2, PACKET, 0));
            body.extend_from_slice(&descriptor::endpoint(ep, 2, PACKET, 0));
        }
        let (vendor, product) = if self.old_ids { (OLD_VID, OLD_PID) } else { (VID, PID) };
        let device = DeviceDescriptor {
            usb: 0x0200,
            class,
            max_packet0: 64,
            vendor,
            product,
            device: 0x1100,
            strings: [1, 2, 3],
            configurations: 1,
        };
        Descriptors {
            speed: Speed::High,
            device: device.bytes(),
            configs: vec![descriptor::configuration(1, 0, 0x80, 500, &body)],
            strings: vec![self.manufacturer.clone(), self.product.clone(), self.serial.clone()],
        }
    }

    /// The MCU firmware version it reports.
    pub fn mcu_version(&self) -> u32 {
        self.mcu
    }

    /// Whether the FPGA runs a bitstream.
    pub fn fpga_running(&self) -> bool {
        self.fpga == Fpga::Running
    }

    /// Whether a capture is armed.
    pub fn armed(&self) -> bool {
        self.capture.is_some()
    }

    /// A register's value, as last written or reset.
    pub fn reg(&self, address: u32) -> u32 {
        self.regs.get(&address).copied().unwrap_or(0)
    }

    /// The channels of the variant.
    fn channels(&self) -> u32 {
        if (1..=3).contains(&self.variant) { 16 } else { 32 }
    }

    fn channel_mask(&self) -> u32 {
        if self.channels() == 32 { u32::MAX } else { 0xffff }
    }

    /// The FPGA comes up with a bitstream: its registers read 0.
    fn load_bitstream(&mut self) {
        self.fpga = Fpga::Running;
        self.out_of_step = false;
        self.regs.retain(|a, _| *a >= 0x2000);
        self.late_left = self.fpga_late;
    }

    fn read(&mut self, address: u32, v: &mut Violations) -> u32 {
        if !READ.contains(&address) {
            v.report(format!("a read of register {address:#06x}, which the driver has no path to"));
        }
        match address {
            REG_MCU_FW_VERSION => return self.mcu,
            REG_DEV_VARIANT => return self.variant,
            a if a >= 0x2000 => return self.reg(a),
            _ => {}
        }
        if self.fpga != Fpga::Running {
            return u32::MAX;
        }
        if address == REG_CLK_CONF && self.late_left > 0 {
            self.late_left -= 1;
            return u32::MAX;
        }
        self.reg(address)
    }

    /// A register write; whether the MCU answers it.
    fn write(&mut self, address: u32, value: u32, v: &mut Violations) -> bool {
        if !WRITTEN.contains(&address) {
            v.report(format!("a write of register {address:#06x}, which the driver has no path to"));
        }
        if address < 0x2000 && self.fpga != Fpga::Running {
            v.report(format!("a write of FPGA register {address:#06x} with no bitstream running"));
        }
        self.regs.insert(address, value);
        match address {
            REG_MCU_RESET => {
                self.mcu_reset();
                return false;
            }
            REG_STOP => self.write_stop(value, v),
            REG_SAMPLER_RESET => {
                if let Some(s) = self.setting.as_mut() {
                    s.sampler_reset = true;
                }
            }
            REG_FWRAM_WRITE_START => self.window.start = Some(value),
            REG_FWRAM_WRITE_END => self.window.end = Some(value),
            REG_FWRAM_WRITE_BANK => self.window.bank = Some(value),
            REG_CHANNEL_EN | REG_TRIG_LOW | REG_TRIG_HIGH | REG_TRIG_RISING | REG_TRIG_FALLING => {
                if value & !self.channel_mask() != 0 {
                    v.report(format!(
                        "register {address:#06x} = {value:#010x}, past the analyzer's {} channels",
                        self.channels()
                    ));
                }
            }
            REG_TRIG_EXT_MODE if value > 5 => {
                v.report(format!("external trigger mode {value}, over 5"));
            }
            REG_CLK_CONF if value & !0xf != 0 => {
                v.report(format!("CLK_CONF {value:#010x}: reserved bits set"));
            }
            _ => {}
        }
        true
    }

    fn mcu_reset(&mut self) {
        if self.mcu_uploaded {
            self.mcu = self.flashes_to;
            self.old_ids = false;
        }
        self.mcu_uploaded = false;
        self.late_since = None;
        self.out_of_step = self.fpga != Fpga::Blank;
        self.regs.retain(|a, _| *a < 0x2000);
        self.window = Window::default();
        self.setting = None;
        self.capture = None;
        self.reply = None;
        self.descriptors = self.make_descriptors();
        self.renumerate = true;
    }

    fn write_stop(&mut self, value: u32, v: &mut Violations) {
        match value {
            u32::MAX => {
                self.capture = None;
                self.setting = Some(Settings::default());
            }
            0 => self.arm(v),
            other => v.report(format!("STOP {other:#010x}, not 0 or ffffffff")),
        }
    }

    /// `STOP` 0: the checks of a capture's setup, then the capture.
    fn arm(&mut self, v: &mut Violations) {
        if self.capture.is_some() {
            v.report("a capture armed while one runs");
        }
        let Some(setting) = self.setting.take() else {
            v.report("a capture armed with no STOP ffffffff before its settings");
            return;
        };
        if self.fpga != Fpga::Running {
            v.report("a capture armed with no bitstream running");
        } else if self.out_of_step {
            v.report("a capture armed with the FPGA out of step with the MCU, which restarted since its bitstream");
        }
        if !setting.sampler_reset {
            v.report("a capture armed with no SAMPLER_RESET since STOP ffffffff");
        }
        let mode = self.reg(REG_MODE);
        if mode & (MODE_INIT | MODE_INIT2) != 0 {
            v.report(format!("a capture armed with MODE {mode:#x}, its setting bits still set"));
        }
        let mask = self.reg(REG_CHANNEL_EN);
        let n = mask.count_ones();
        if mask == 0 {
            v.report("a capture armed with no channel enabled");
        }
        if self.reg(REG_ENABLED_NUM_CH) != n {
            v.report(format!(
                "ENABLED_NUM_CH {} with {n} channels in CHANNEL_EN",
                self.reg(REG_ENABLED_NUM_CH)
            ));
        }
        let (sample_buf, xfer) = (self.reg(REG_SAMPLE_BUFFER_SIZE), self.reg(REG_XFER_BUFFER_SIZE));
        if sample_buf != xfer {
            v.report(format!("SAMPLE_BUFFER_SIZE {sample_buf} and XFER_BUFFER_SIZE {xfer} differ"));
        }
        if xfer == 0 {
            v.report("a capture armed with a transfer size of 0");
        } else if !(xfer as usize).is_multiple_of(PAGE) || n != 0 && !xfer.is_multiple_of(8 * n) {
            v.report(format!("a transfer size of {xfer}, not whole pages and frames of {n} channels"));
        }
        let (clk, div) = (self.reg(REG_CLK_CONF), self.reg(REG_CLK_DIV));
        if div != 0 && clk & 7 != CLK_SELECT_100MHZ {
            v.report(format!("CLK_DIV {div} with base clock {}, not the 100 MHz one", clk & 7));
        }
        let (low, high) = (self.reg(REG_TRIG_LOW), self.reg(REG_TRIG_HIGH));
        let (rise, fall) = (self.reg(REG_TRIG_RISING), self.reg(REG_TRIG_FALLING));
        let all = low | high | rise | fall;
        if all & !mask != 0 {
            v.report(format!("a trigger on channels {:#010x}, which are not enabled", all & !mask));
        }
        let trig_point = self.reg(REG_TRIG_POINT);
        let ext = self.reg(REG_TRIG_EXT_MODE);
        let ext_holds = match ext {
            2 => self.ti,
            4 => !self.ti,
            _ => false,
        };
        let start = u64::from(trig_point);
        let found = if all == 0 && ext == 0 || ext_holds {
            Some((start, 0))
        } else if all == 0 {
            None
        } else {
            (start.max(1)..TRIGGER_SEARCH).find_map(|t| {
                let (was, now) = (sample(t - 1), sample(t));
                let holds = now & low == 0
                    && now & high == high
                    && (rise & fall & (was ^ now)) == rise & fall
                    && (rise & !fall & !was & now) == rise & !fall
                    && (fall & !rise & was & !now) == fall & !rise;
                holds.then_some((t, all))
            })
        };
        let limit = u64::from(self.reg(REG_NUM_SAMPLES_LO)) | u64::from(self.reg(REG_NUM_SAMPLES_HI)) << 32;
        let (at, activated) = found.unwrap_or((0, 0));
        self.capture = Some(Capture {
            mask,
            first: at - start.min(at),
            pos_real: if found.is_some() { trig_point.wrapping_add(1) } else { 0 },
            activated,
            at,
            held: self.trigger_polls,
            polls: 0,
            fired: false,
            frames: (limit != 0).then(|| limit.div_ceil(64)),
            sent: 0,
            transfers: 0,
            xfer: xfer as usize,
        });
    }

    /// Request `b0`: the samples so far, the channels that fired and the
    /// trigger's place.
    fn trigger_status(&mut self) -> Reply {
        let mut out = [0u8; 16];
        if let Some(c) = self.capture.as_mut() {
            c.polls += 1;
            if c.polls <= self.stall_status {
                return Reply::Stall;
            }
            let ready = c.pos_real != 0 && c.held == 0;
            if c.held > 0 {
                c.held -= 1;
            }
            let taken = if ready { c.at + 1 } else { u64::from(c.polls) * 64 };
            out[..8].copy_from_slice(&taken.to_le_bytes());
            if ready {
                c.fired = true;
                out[8..12].copy_from_slice(&c.activated.to_le_bytes());
                out[12..].copy_from_slice(&c.pos_real.to_le_bytes());
            }
        }
        Reply::Data(out.to_vec())
    }

    fn register_request(&mut self, data: &[u8], v: &mut Violations) -> Reply {
        if data.len() != 16 {
            v.report(format!("a register request of {} bytes, not 16", data.len()));
            return Reply::Stall;
        }
        let word = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let (key, len, address, value) = (word(0), word(4), word(8), word(12));
        if self.stall_reg.contains(&address) {
            return Reply::Stall;
        }
        if self.reply.is_some() {
            v.report("a register request before the answer to the one before was read");
        }
        if len != 8 {
            v.report(format!("a register request with length {len}, not 8"));
        }
        let answer = match key {
            KEY_READ => {
                if value != 0 {
                    v.report(format!("a read of {address:#06x} with value {value:#x}, not 0"));
                }
                Some(self.read(address, v))
            }
            KEY_WRITE => self.write(address, value, v).then(|| {
                if self.nack_reg.contains(&address) { value } else { WRITE_ACK }
            }),
            other => {
                v.report(format!("a register request with key {other:#010x}"));
                None
            }
        };
        if let Some(a) = answer.filter(|_| !self.mute_reg.contains(&address)) {
            let mut r = [0u8; 16];
            r[..4].copy_from_slice(&key.to_le_bytes());
            r[4..8].copy_from_slice(&len.to_le_bytes());
            r[8..12].copy_from_slice(&address.to_le_bytes());
            r[12..].copy_from_slice(&a.to_le_bytes());
            self.reply = Some(r);
        }
        Reply::ack()
    }

    fn upload(&mut self, data: &[u8], v: &mut Violations) -> Reply {
        if self.window.bank == Some(FWRAM_MCU) {
            if self.mcu_held() {
                // The window stays for the transfer, offered again.
                return Reply::Nak;
            }
            if let Some(n) = self.mcu_takes {
                self.window = Window::default();
                return Reply::Data(vec![0; n.min(data.len())]);
            }
        }
        let w = std::mem::take(&mut self.window);
        let (Some(start), Some(end), Some(bank)) = (w.start, w.end, w.bank) else {
            v.report("a firmware upload with FWRAM_WRITE_START, _END or _BANK unwritten since the last");
            return Reply::ack();
        };
        if data.len() != end as usize {
            v.report(format!("a firmware upload of {} bytes, FWRAM_WRITE_END says {end}", data.len()));
        }
        if !(start as usize).is_multiple_of(PAGE) || !(end as usize).is_multiple_of(PAGE) {
            v.report(format!("a firmware window {start:#x}+{end:#x}, not whole pages"));
        }
        match bank {
            FWRAM_MCU => {
                if start != FWRAM_MCU_ADDR {
                    v.report(format!("MCU firmware at {start:#x}, the application starts at c000"));
                }
                let want = padded(&self.standins[0], FWRAM_MCU_SIZE, 0xff);
                if data == want.as_slice() {
                    self.mcu_uploaded = true;
                } else {
                    v.report(format!("an MCU image of {} bytes that is not {}'s stand-in in 48 KiB of ff", data.len(), MCU_FW.0));
                }
            }
            FWRAM_FPGA => {
                if start != 0 {
                    v.report(format!("a bitstream at {start:#x}, not 0"));
                }
                let stage = |i: usize| padded(&self.standins[i], align_4k(self.standins[i].len()), 0);
                if data == stage(1).as_slice() {
                    self.fpga = Fpga::Half;
                } else if data == stage(2).as_slice() {
                    if self.fpga == Fpga::Half {
                        self.load_bitstream();
                    } else {
                        v.report("FPGA stage 2 with no stage 1 before it");
                    }
                } else {
                    v.report(format!("a bitstream of {} bytes that is neither stage's stand-in with its zeros", data.len()));
                }
            }
            other => v.report(format!("a firmware upload to bank {other}, not 0 (MCU) or 4 (FPGA)")),
        }
        Reply::ack()
    }

    /// Whether the MCU image is held back (`mcu-late`).
    fn mcu_held(&mut self) -> bool {
        let Some(late) = self.mcu_late else { return false };
        let since = *self.late_since.get_or_insert_with(Instant::now);
        if since.elapsed() < late {
            return true;
        }
        self.late_since = None;
        false
    }

    fn samples(&mut self, max: usize, v: &mut Violations) -> Reply {
        let Some(mut c) = self.capture.filter(|c| c.fired) else { return Reply::Nak };
        let frame = 8 * c.mask.count_ones() as usize;
        if frame == 0 || c.frames.is_some_and(|f| c.sent >= f) {
            return Reply::Nak;
        }
        c.transfers += 1;
        if max < c.xfer {
            v.report(format!("a sample transfer of {max} bytes, short of the transfer size {}", c.xfer));
        }
        if self.stall_in == Some(c.transfers) {
            self.capture = Some(c);
            return Reply::Stall;
        }
        let mut n = (max.min(c.xfer) / frame) as u64;
        if let Some(f) = c.frames {
            n = n.min(f - c.sent);
        }
        let mut data = frames(c.first + c.sent * 64, n as usize, c.mask);
        c.sent += n;
        if self.ragged == Some(c.transfers) {
            data.truncate(data.len().saturating_sub(8));
        }
        self.capture = Some(c);
        Reply::Data(data)
    }
}

impl DeviceModel for PxLogic {
    fn name(&self) -> &'static str {
        NAME
    }

    fn descriptors(&self) -> &Descriptors {
        &self.descriptors
    }

    fn control(&mut self, setup: Setup, _data: &[u8], v: &mut Violations) -> Reply {
        if (setup.request_type, setup.request) != (0xc0, REQ_TRIGGER_STATUS) {
            v.report(format!(
                "request {:#04x} {:#04x}: not the trigger status (c0 b0)",
                setup.request_type, setup.request
            ));
            return Reply::Stall;
        }
        if setup.value != 0 || setup.index != 0 || setup.length != 16 {
            v.report(format!(
                "trigger status with value {:#x}, index {:#x}, length {}, not 0, 0, 16",
                setup.value, setup.index, setup.length
            ));
        }
        self.trigger_status()
    }

    fn out(&mut self, ep: u8, data: &[u8], v: &mut Violations) -> Reply {
        match ep {
            EP_REG => self.register_request(data, v),
            EP_FWRAM => self.upload(data, v),
            other => {
                v.report(format!("OUT transfer to endpoint {other}, which the driver does not use"));
                Reply::Stall
            }
        }
    }

    fn in_transfer(&mut self, ep: u8, max: usize, v: &mut Violations) -> Reply {
        match ep {
            EP_REG => self.reply.take().map_or(Reply::Nak, |r| Reply::Data(r.to_vec())),
            EP_SAMPLES => self.samples(max, v),
            other => {
                v.report(format!("IN transfer from endpoint {other}, which the driver does not use"));
                Reply::Stall
            }
        }
    }

    fn reset(&mut self) {
        // A bus reset or the attach after the MCU's restart: what the
        // MCU holds goes, the firmware and the FPGA's bitstream stay.
        self.reply = None;
        self.window = Window::default();
        self.setting = None;
        self.capture = None;
    }

    fn take_renumeration(&mut self) -> bool {
        std::mem::take(&mut self.renumerate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    fn request(key: u32, address: u32, value: u32) -> Vec<u8> {
        [key, 8, address, value].iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn answer(dev: &mut dyn DeviceModel, v: &mut Violations) -> Option<u32> {
        match dev.in_transfer(EP_REG, 512, v) {
            Reply::Data(d) => Some(u32::from_le_bytes([d[12], d[13], d[14], d[15]])),
            _ => None,
        }
    }

    fn read(dev: &mut dyn DeviceModel, address: u32, v: &mut Violations) -> u32 {
        assert_eq!(dev.out(EP_REG, &request(KEY_READ, address, 0), v), Reply::ack());
        answer(dev, v).expect("an answer")
    }

    fn write(dev: &mut dyn DeviceModel, address: u32, value: u32, v: &mut Violations) -> Option<u32> {
        dev.out(EP_REG, &request(KEY_WRITE, address, value), v);
        answer(dev, v)
    }

    fn expect(v: &mut Violations, want: &[&str]) {
        let got = v.drain();
        assert_eq!(got.len(), want.len(), "{got:?}");
        for (g, w) in got.iter().zip(want) {
            assert!(g.contains(w), "{g:?} lacks {w:?}");
        }
    }

    fn status(dev: &mut dyn DeviceModel, v: &mut Violations) -> (u64, u32, u32) {
        let s = Setup { request_type: 0xc0, request: REQ_TRIGGER_STATUS, value: 0, index: 0, length: 16 };
        match dev.control(s, &[], v) {
            Reply::Data(d) => (
                u64::from_le_bytes(d[..8].try_into().unwrap()),
                u32::from_le_bytes(d[8..12].try_into().unwrap()),
                u32::from_le_bytes(d[12..].try_into().unwrap()),
            ),
            other => panic!("no status: {other:?}"),
        }
    }

    fn upload(dev: &mut dyn DeviceModel, bank: u32, start: u32, image: &[u8], v: &mut Violations) {
        write(dev, REG_FWRAM_WRITE_START, start, v);
        write(dev, REG_FWRAM_WRITE_END, image.len() as u32, v);
        write(dev, REG_FWRAM_WRITE_BANK, bank, v);
        assert_eq!(dev.out(EP_FWRAM, image, v), Reply::ack());
    }

    fn bitstream(dev: &mut dyn DeviceModel, v: &mut Violations) {
        for (name, size) in [FPGA_STAGE1, FPGA_STAGE2] {
            upload(dev, FWRAM_FPGA, 0, &padded(&stand_in(name, size), align_4k(size), 0), v);
        }
    }

    /// The driver's setup of a capture, `px_logic_send_config()`, then the
    /// arming.
    fn setup(dev: &mut dyn DeviceModel, mask: u32, limit: u32, xfer: u32, trig: [u32; 4], point: u32, v: &mut Violations) {
        for (a, val) in [
            (REG_PWM_VREF_PERIOD, 11999),
            (REG_PWM_VREF_DUTY, 3599),
            (REG_CHANNEL_EN, 0),
            (REG_MODE, 5),
            (REG_MODE, 0x15),
            (REG_MODE, 5),
            (REG_STOP, u32::MAX),
            (REG_SAMPLE_BUFFER_SIZE, xfer),
            (REG_XFER_BUFFER_SIZE, xfer),
            (REG_NUM_SAMPLES_LO, limit),
            (REG_NUM_SAMPLES_HI, 0),
            (REG_TRIG_EXT_MODE, 0),
            (REG_TRIG_OUT_EN, 1),
            (REG_CLK_CONF, 7),
            (REG_CLK_DIV, 9),
            (REG_ENABLED_NUM_CH, mask.count_ones()),
            (REG_SAMPLER_RESET, 0),
            (REG_TRIG_POINT, point),
            (REG_TRIG_LOW, trig[0]),
            (REG_TRIG_HIGH, trig[1]),
            (REG_TRIG_RISING, trig[2]),
            (REG_TRIG_FALLING, trig[3]),
            (REG_CHANNEL_EN, mask),
            (REG_MODE, 0),
            (REG_STOP, 0),
        ] {
            assert_eq!(write(dev, a, val, v), Some(WRITE_ACK), "{a:#x}");
        }
    }

    fn ready() -> (Box<dyn DeviceModel>, Violations) {
        let mut v = Violations::default();
        let mut dev = build(&opts(&[("fpga", "1")])).unwrap();
        assert_eq!(read(dev.as_mut(), REG_CLK_CONF, &mut v), 0);
        (dev, v)
    }

    #[test]
    fn standin_sizes_match_the_firmware_list() {
        let list = include_str!("../../../tools/emu/px-logic.firmware");
        let mut got: Vec<(&str, usize)> = list
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .map(|l| {
                let (n, s) = l.split_once(' ').unwrap();
                (n, s.trim().parse().unwrap())
            })
            .collect();
        let mut want = vec![MCU_FW, FPGA_STAGE1, FPGA_STAGE2];
        got.sort_unstable();
        want.sort_unstable();
        assert_eq!(got, want);
    }

    #[test]
    fn descriptors_are_the_logic_32s() {
        let dev = build(&[]).unwrap();
        let d = dev.descriptors();
        assert_eq!(&d.device[8..12], &[0xc0, 0x16, 0xdc, 0x05]);
        assert_eq!(d.strings[0], "PX");
        let old = build(&opts(&[("ids", "old")])).unwrap();
        assert_eq!(&old.descriptors().device[8..12], &[0x86, 0x1a, 0x37, 0x52]);
        assert!(build(&opts(&[("model", "8")])).is_err());
        assert!(build(&opts(&[("nonsense", "1")])).is_err());
    }

    #[test]
    fn the_scan_reads_variant_and_version() {
        let mut v = Violations::default();
        let mut dev = build(&opts(&[("model", "16plus")])).unwrap();
        assert_eq!(read(dev.as_mut(), REG_DEV_VARIANT, &mut v), 2);
        assert_eq!(read(dev.as_mut(), REG_MCU_FW_VERSION, &mut v), MCU_FW_VERSION);
        // No bitstream: the sanity check's registers read all ones.
        assert_eq!(read(dev.as_mut(), REG_CLK_CONF, &mut v), u32::MAX);
        expect(&mut v, &[]);
    }

    #[test]
    fn an_mcu_upload_and_reset_renumerate_on_the_new_ids() {
        let mut v = Violations::default();
        let mut dev = build(&opts(&[("ids", "old"), ("mcu", "56900027")])).unwrap();
        assert_eq!(read(dev.as_mut(), REG_MCU_FW_VERSION, &mut v), 0x5690_0027);
        let image = padded(&stand_in(MCU_FW.0, MCU_FW.1), FWRAM_MCU_SIZE, 0xff);
        upload(dev.as_mut(), FWRAM_MCU, FWRAM_MCU_ADDR, &image, &mut v);
        assert!(!dev.take_renumeration());
        // The reset is not answered.
        assert_eq!(write(dev.as_mut(), REG_MCU_RESET, 0, &mut v), None);
        assert!(dev.take_renumeration());
        assert!(!dev.take_renumeration());
        dev.reset();
        assert_eq!(&dev.descriptors().device[8..12], &[0xc0, 0x16, 0xdc, 0x05]);
        assert_eq!(read(dev.as_mut(), REG_MCU_FW_VERSION, &mut v), MCU_FW_VERSION);
        expect(&mut v, &[]);
    }

    #[test]
    fn a_reset_with_no_image_keeps_the_version() {
        let mut v = Violations::default();
        let mut dev = build(&opts(&[("mcu", "56900027")])).unwrap();
        write(dev.as_mut(), REG_MCU_RESET, 0, &mut v);
        dev.reset();
        assert_eq!(read(dev.as_mut(), REG_MCU_FW_VERSION, &mut v), 0x5690_0027);
    }

    #[test]
    fn the_bitstream_takes_both_stages_in_order() {
        let mut v = Violations::default();
        let mut dev = build(&[]).unwrap();
        bitstream(dev.as_mut(), &mut v);
        assert_eq!(read(dev.as_mut(), REG_CLK_CONF, &mut v), 0);
        assert_eq!(read(dev.as_mut(), REG_CLK_DIV, &mut v), 0);
        assert_eq!(read(dev.as_mut(), REG_STOP, &mut v), 0);
        expect(&mut v, &[]);
        let mut set = build(&opts(&[("fpga", "1"), ("reg", "14:7"), ("reg", "2024:3e8")])).unwrap();
        assert_eq!(read(set.as_mut(), REG_CLK_CONF, &mut v), 7);
        assert_eq!(read(set.as_mut(), REG_NUM_SAMPLES_LO, &mut v), 1000);
        assert!(build(&opts(&[("reg", "14")])).is_err());
        let mut late = build(&opts(&[("fpga-late", "2")])).unwrap();
        bitstream(late.as_mut(), &mut v);
        assert_eq!(read(late.as_mut(), REG_CLK_CONF, &mut v), u32::MAX);
        assert_eq!(read(late.as_mut(), REG_CLK_CONF, &mut v), u32::MAX);
        assert_eq!(read(late.as_mut(), REG_CLK_CONF, &mut v), 0);
    }

    #[test]
    fn upload_violations() {
        let mut v = Violations::default();
        let mut dev = build(&[]).unwrap();
        dev.out(EP_FWRAM, &[0; 4096], &mut v);
        expect(&mut v, &["unwritten"]);
        let s2 = padded(&stand_in(FPGA_STAGE2.0, FPGA_STAGE2.1), align_4k(FPGA_STAGE2.1), 0);
        upload(dev.as_mut(), FWRAM_FPGA, 0, &s2, &mut v);
        expect(&mut v, &["stage 2 with no stage 1"]);
        upload(dev.as_mut(), FWRAM_FPGA, 0, &[1; 8192], &mut v);
        expect(&mut v, &["neither stage"]);
        upload(dev.as_mut(), 2, 0, &[0; 4096], &mut v);
        expect(&mut v, &["bank 2"]);
        upload(dev.as_mut(), FWRAM_MCU, 0, &[0xff; 4096], &mut v);
        expect(&mut v, &["starts at c000", "not px-logic-mcu.fw's stand-in"]);
        write(dev.as_mut(), REG_FWRAM_WRITE_START, 0x800, &mut v);
        write(dev.as_mut(), REG_FWRAM_WRITE_END, 4096, &mut v);
        write(dev.as_mut(), REG_FWRAM_WRITE_BANK, FWRAM_FPGA, &mut v);
        dev.out(EP_FWRAM, &[0; 100], &mut v);
        expect(&mut v, &["FWRAM_WRITE_END says 4096", "not whole pages", "not 0", "neither stage"]);
    }

    #[test]
    fn mcu_image_late_or_in_part() {
        let mut v = Violations::default();
        let image = padded(&stand_in(MCU_FW.0, MCU_FW.1), FWRAM_MCU_SIZE, 0xff);
        let window = |dev: &mut dyn DeviceModel, v: &mut Violations| {
            write(dev, REG_FWRAM_WRITE_START, FWRAM_MCU_ADDR, v);
            write(dev, REG_FWRAM_WRITE_END, FWRAM_MCU_SIZE as u32, v);
            write(dev, REG_FWRAM_WRITE_BANK, FWRAM_MCU, v);
        };
        let mut late = build(&opts(&[("mcu", "56900027"), ("mcu-late", "50")])).unwrap();
        window(late.as_mut(), &mut v);
        assert_eq!(late.out(EP_FWRAM, &image, &mut v), Reply::Nak);
        assert_eq!(late.out(EP_FWRAM, &image, &mut v), Reply::Nak);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(late.out(EP_FWRAM, &image, &mut v), Reply::ack());
        expect(&mut v, &[]);
        late.out(EP_REG, &request(KEY_WRITE, REG_MCU_RESET, 0), &mut v);
        assert_eq!(read(late.as_mut(), REG_MCU_FW_VERSION, &mut v), MCU_FW_VERSION);
        let mut part = build(&opts(&[("mcu", "56900027"), ("mcu-takes", "20480")])).unwrap();
        window(part.as_mut(), &mut v);
        assert_eq!(part.out(EP_FWRAM, &image, &mut v), Reply::Data(vec![0; 20480]));
        expect(&mut v, &[]);
        part.out(EP_REG, &request(KEY_WRITE, REG_MCU_RESET, 0), &mut v);
        assert_eq!(read(part.as_mut(), REG_MCU_FW_VERSION, &mut v), 0x5690_0027);
        assert!(build(&opts(&[("mcu-takes", "0")])).is_err());
    }

    #[test]
    fn register_violations() {
        let mut v = Violations::default();
        let mut dev = build(&[]).unwrap();
        assert_eq!(dev.out(EP_REG, &[0; 8], &mut v), Reply::Stall);
        expect(&mut v, &["8 bytes, not 16"]);
        dev.out(EP_REG, &request(0x1234_0000, REG_MODE, 0), &mut v);
        expect(&mut v, &["key 0x12340000"]);
        let mut odd = request(KEY_READ, REG_DEV_VARIANT, 0);
        odd[4] = 9;
        dev.out(EP_REG, &odd, &mut v);
        expect(&mut v, &["length 9"]);
        dev.out(EP_REG, &request(KEY_READ, REG_DEV_VARIANT, 0), &mut v);
        expect(&mut v, &["before the answer"]);
        answer(dev.as_mut(), &mut v);
        read(dev.as_mut(), 0x2000, &mut v);
        expect(&mut v, &["read of register 0x2000"]);
        dev.out(EP_REG, &request(KEY_READ, REG_DEV_VARIANT, 5), &mut v);
        answer(dev.as_mut(), &mut v);
        expect(&mut v, &["with value 0x5"]);
        write(dev.as_mut(), 0x2054, 1, &mut v);
        expect(&mut v, &["write of register 0x2054"]);
        write(dev.as_mut(), REG_MODE, 1, &mut v);
        expect(&mut v, &["no bitstream running"]);
        let (mut dev, mut v) = ready();
        write(dev.as_mut(), REG_CHANNEL_EN, 0x1_0000, &mut v);
        expect(&mut v, &[]);
        let mut small = build(&opts(&[("fpga", "1"), ("model", "16pro")])).unwrap();
        write(small.as_mut(), REG_CHANNEL_EN, 0x1_0000, &mut v);
        write(small.as_mut(), REG_TRIG_EXT_MODE, 6, &mut v);
        write(small.as_mut(), REG_CLK_CONF, 0x10, &mut v);
        write(small.as_mut(), REG_STOP, 2, &mut v);
        expect(&mut v, &["past the analyzer's 16 channels", "over 5", "reserved bits", "not 0 or ffffffff"]);
        assert_eq!(dev.out(4, &[0; 4], &mut v), Reply::Stall);
        assert_eq!(dev.in_transfer(3, 512, &mut v), Reply::Stall);
        let s = Setup { request_type: 0x40, request: 0xb1, value: 0, index: 0, length: 0 };
        assert_eq!(dev.control(s, &[], &mut v), Reply::Stall);
        let s = Setup { request_type: 0xc0, request: REQ_TRIGGER_STATUS, value: 1, index: 0, length: 16 };
        dev.control(s, &[], &mut v);
        expect(&mut v, &["OUT transfer to endpoint 4", "IN transfer from endpoint 3", "not the trigger status", "value 0x1"]);
    }

    #[test]
    fn a_capture_with_no_trigger() {
        let (mut dev, mut v) = ready();
        setup(dev.as_mut(), 0b11, 100, 8192, [0; 4], 0, &mut v);
        assert_eq!(dev.in_transfer(EP_SAMPLES, 8192, &mut v), Reply::Nak);
        assert_eq!(status(dev.as_mut(), &mut v), (1, 0, 1));
        // 100 samples are two frames of two stripes.
        let Reply::Data(d) = dev.in_transfer(EP_SAMPLES, 8192, &mut v) else { panic!() };
        assert_eq!(d.len(), 32);
        assert_eq!(u64::from_le_bytes(d[..8].try_into().unwrap()), 0xaaaa_aaaa_aaaa_aaaa);
        assert_eq!(u64::from_le_bytes(d[8..16].try_into().unwrap()), 0xcccc_cccc_cccc_cccc);
        assert_eq!(dev.in_transfer(EP_SAMPLES, 8192, &mut v), Reply::Nak);
        expect(&mut v, &[]);
    }

    #[test]
    fn a_trigger_is_looked_for_in_the_samples() {
        let (mut dev, mut v) = ready();
        // D3 rises at sample 8, 24, ...: from 10 on, at 24.
        setup(dev.as_mut(), 0xff, 1000, 8192, [0, 0, 1 << 3, 0], 10, &mut v);
        assert_eq!(status(dev.as_mut(), &mut v), (25, 1 << 3, 11));
        let Reply::Data(d) = dev.in_transfer(EP_SAMPLES, 8192, &mut v) else { panic!() };
        // The samples start 10 before sample 24.
        let d0 = u64::from_le_bytes(d[..8].try_into().unwrap());
        assert_eq!(d0 & 1, 0);
        assert_eq!(d.len(), 16 * 64);
        expect(&mut v, &[]);
        // A level that holds from the start, and an edge with no edge.
        let (mut dev, mut v) = ready();
        setup(dev.as_mut(), 0xff, 1000, 8192, [1 << 7, 0, 0, 0], 0, &mut v);
        assert_eq!(status(dev.as_mut(), &mut v).2, 1);
        let (mut dev, mut v) = ready();
        setup(dev.as_mut(), 0xff, 1000, 8192, [0, 0, 1 << 2, 1 << 2], 0, &mut v);
        assert_eq!(status(dev.as_mut(), &mut v), (5, 1 << 2, 1));
    }

    #[test]
    fn an_external_trigger() {
        let mut v = Violations::default();
        for (ti, mode, fires) in [("0", 4, true), ("1", 4, false), ("1", 2, true), ("0", 1, false)] {
            let mut dev = build(&opts(&[("fpga", "1"), ("ti", ti)])).unwrap();
            setup(dev.as_mut(), 1, 64, 4096, [0; 4], 0, &mut v);
            write(dev.as_mut(), REG_STOP, u32::MAX, &mut v);
            write(dev.as_mut(), REG_TRIG_EXT_MODE, mode, &mut v);
            write(dev.as_mut(), REG_SAMPLER_RESET, 0, &mut v);
            write(dev.as_mut(), REG_STOP, 0, &mut v);
            assert_eq!(status(dev.as_mut(), &mut v).2 != 0, fires, "ti={ti} mode={mode}");
        }
        expect(&mut v, &[]);
    }

    #[test]
    fn held_and_stalled_polls() {
        let mut v = Violations::default();
        let mut dev = build(&opts(&[("fpga", "1"), ("trigger-polls", "2"), ("stall-status", "1")])).unwrap();
        setup(dev.as_mut(), 1, 64, 4096, [0; 4], 0, &mut v);
        let s = Setup { request_type: 0xc0, request: REQ_TRIGGER_STATUS, value: 0, index: 0, length: 16 };
        assert_eq!(dev.control(s, &[], &mut v), Reply::Stall);
        assert_eq!(status(dev.as_mut(), &mut v).2, 0);
        assert_eq!(status(dev.as_mut(), &mut v).2, 0);
        assert_eq!(status(dev.as_mut(), &mut v).2, 1);
        expect(&mut v, &[]);
    }

    #[test]
    fn capture_violations() {
        let (mut dev, mut v) = ready();
        write(dev.as_mut(), REG_STOP, 0, &mut v);
        expect(&mut v, &["no STOP ffffffff"]);
        for (a, val) in [
            (REG_STOP, u32::MAX),
            (REG_MODE, 5),
            (REG_SAMPLE_BUFFER_SIZE, 4096),
            (REG_XFER_BUFFER_SIZE, 100),
            (REG_CLK_CONF, 0),
            (REG_CLK_DIV, 3),
            (REG_PWM_VREF_PERIOD, 10),
            (REG_PWM_VREF_DUTY, 20),
            (REG_TRIG_LOW, 1),
            (REG_TRIG_HIGH, 1),
            (REG_TRIG_RISING, 4),
            (REG_CHANNEL_EN, 3),
            (REG_ENABLED_NUM_CH, 3),
            (REG_STOP, 0),
        ] {
            write(dev.as_mut(), a, val, &mut v);
        }
        expect(
            &mut v,
            &[
                "no SAMPLER_RESET",
                "setting bits still set",
                "ENABLED_NUM_CH 3",
                "differ",
                "not whole pages",
                "not the 100 MHz one",
                "not enabled",
            ],
        );
        write(dev.as_mut(), REG_STOP, 0, &mut v);
        let got = v.drain();
        assert!(got.iter().any(|g| g.contains("while one runs")), "{got:?}");
        let mut blank = build(&[]).unwrap();
        write(blank.as_mut(), REG_STOP, u32::MAX, &mut v);
        write(blank.as_mut(), REG_SAMPLER_RESET, 0, &mut v);
        write(blank.as_mut(), REG_CHANNEL_EN, 0, &mut v);
        v.drain();
        write(blank.as_mut(), REG_STOP, 0, &mut v);
        let got = v.drain();
        assert!(got.iter().any(|g| g.contains("no bitstream running")), "{got:?}");
        assert!(got.iter().any(|g| g.contains("no channel enabled")), "{got:?}");
        assert!(got.iter().any(|g| g.contains("transfer size of 0")), "{got:?}");
        // An MCU reset leaves the FPGA out of step.
        let (mut dev, mut v) = ready();
        write(dev.as_mut(), REG_MCU_RESET, 0, &mut v);
        dev.reset();
        setup(dev.as_mut(), 1, 64, 4096, [0; 4], 0, &mut v);
        expect(&mut v, &["out of step"]);
        // A sample transfer under the transfer size.
        let (mut dev, mut v) = ready();
        setup(dev.as_mut(), 1, 64, 8192, [0; 4], 0, &mut v);
        status(dev.as_mut(), &mut v);
        dev.in_transfer(EP_SAMPLES, 4096, &mut v);
        expect(&mut v, &["short of the transfer size"]);
    }

    #[test]
    fn faults() {
        let mut v = Violations::default();
        let mut dev = build(&opts(&[("stall-reg", "2058"), ("mute-reg", "2034"), ("fpga", "1"), ("nack-reg", "0")])).unwrap();
        assert_eq!(dev.out(EP_REG, &request(KEY_READ, REG_DEV_VARIANT, 0), &mut v), Reply::Stall);
        dev.out(EP_REG, &request(KEY_READ, REG_MCU_FW_VERSION, 0), &mut v);
        assert_eq!(dev.in_transfer(EP_REG, 512, &mut v), Reply::Nak);
        assert_eq!(write(dev.as_mut(), REG_MODE, 0, &mut v), Some(0));
        expect(&mut v, &[]);
        let mut dev = build(&opts(&[("fpga", "1"), ("stall-in", "2"), ("ragged", "1")])).unwrap();
        setup(dev.as_mut(), 1, 64 * 600, 4096, [0; 4], 0, &mut v);
        status(dev.as_mut(), &mut v);
        let Reply::Data(d) = dev.in_transfer(EP_SAMPLES, 4096, &mut v) else { panic!() };
        assert_eq!(d.len(), 4096 - 8);
        assert_eq!(dev.in_transfer(EP_SAMPLES, 4096, &mut v), Reply::Stall);
        expect(&mut v, &[]);
    }

    #[test]
    fn frames_are_stripes_of_the_counter() {
        // Channel 16 is the inverse of channel 0 in the first 65536 samples.
        let f = frames(0, 1, 1 | 1 << 16);
        let w0 = u64::from_le_bytes(f[..8].try_into().unwrap());
        let w16 = u64::from_le_bytes(f[8..].try_into().unwrap());
        assert_eq!(w0, !w16);
        assert_eq!(sample(0x1_0000) >> 16, 0xfffe);
    }
}
