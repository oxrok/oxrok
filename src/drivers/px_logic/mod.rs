// Counterpart in sigrok:
//   libsigrok/src/hardware/px-logic/api.c,
//   libsigrok/src/hardware/px-logic/protocol.c (the acquisition),
//   Copyright (C) 2024-2026 PXView Developers <913461865@qq.com>,
//   Copyright (C) 2026 dogtopus <dogtopus@users.noreply.github.com>
//   (libsigrok a6d636fa).
// This file is a port of the sigrok counterpart, GPL-3.0-or-later like it.

//! px-logic: the PX Logic 32, Logic 16 Pro, Logic 16 Plus and Logic 16
//! Base logic analyzers, a WCH CH569 in front of an FPGA with up to 4 Gbit
//! of sample memory, two PWM outputs and a trigger input and output.
//!
//! The driver is not in sigrok. Its counterpart is the one dogtopus wrote
//! and proposed to sigrok in pull request 284, which oxrok's oracle carries
//! (`oxrok/libsigrok`, `src/hardware/px-logic`); the protocol is
//! summarised in [`protocol`]. The analyzers share `16c0:05dc`, the id
//! anyone may use with libusb, and are told from other devices on it by
//! their manufacturer string, `PX`; older firmware has `1a86:5237`.
//!
//! The analyzer needs three files (`docs/DEVICES.md`): the MCU's firmware,
//! uploaded by the scan when the MCU reports another version than
//! [`protocol::MCU_FW_VERSION`], and the two stages of the FPGA's
//! bitstream, uploaded by the open when the FPGA runs none.
//!
//! The scan, the open and a capture send what the C driver sends, in its
//! order (checked with the emulator, `tools/emu/px-logic.sh`). Where this
//! driver differs from it:
//!
//! - The scan opens the device once, where C opens it for its strings
//!   and again for its registers, and like C's keeps nothing open.
//! - The MCU firmware file is looked at before it is uploaded
//!   ([`protocol::check_mcu_image`]): a vendor image of another version
//!   than this driver speaks to is refused, where the C driver uploads
//!   whatever has the name, finds the old version again at the next scan
//!   and uploads again. A file the driver does not know is uploaded, once
//!   for each analyzer in a program's run: when the MCU still reports
//!   another version afterwards, the next scan says so and leaves it.
//! - The MCU image gets [`protocol::MCU_PROGRAM_TIMEOUT`], 10 s, to go
//!   out; C gives it 100 ms, treats a timeout as the device busy with
//!   its flash and restarts the MCU whatever went out. The vendor's
//!   `PXView` waits without a limit and restarts the MCU only after the
//!   whole image, refusing the restart after a failed upload, as the MCU
//!   may then not come back. This driver does the same: an image that
//!   went out in part (a timeout, or a failed transfer) leaves the MCU
//!   running, is logged with the bytes sent, and the analyzer's port is
//!   remembered, so that the next scan of the run refuses to upload
//!   again rather than write the flash at every scan of a frontend. A
//!   timeout on libusb's backend does not count the bytes sent, nusb's
//!   does; both are a part. In the emulator (`mcu-late=MS`,
//!   `mcu-takes=N`) these cases differ from the oracle's.
//! - After the MCU restarted, an analyzer that had the older ids is
//!   found by its port under either pair. The C driver waits for the ids
//!   it scanned and gives up after 5 s.
//! - The FPGA gets its bitstream again at the first open after the MCU
//!   restarted, also when another scan found the analyzer in between;
//!   the C driver's second scan forgets the restart.
//! - A samplerate the clocks cannot make is refused when it is set; the
//!   C driver takes it and fails the start.
//! - Under 3.2768 MHz the C driver computes a transfer size of 0 and
//!   cannot start, so its listed 1 and 2 MHz never run. This driver asks
//!   for one page a channel there, which no C run and no analyzer has
//!   confirmed.
//! - A threshold over 6.668 V, which the reference cannot make, is
//!   refused; the C driver sends a duty over the period.
//! - A capture with no logic channel is refused (C divides by zero), and
//!   so is a PWM setting during a capture.
//! - With no sample limit a capture runs until it is stopped. The C
//!   driver ends it after its first transfer.
//! - A capture whose transfer fails or brings a part of a frame, or whose
//!   samples stop for 3 s short of the limit, is a failed capture. The C
//!   driver logs the first two and ends as any other, and waits for ever
//!   on the third.
//! - A trigger poll waits 500 ms for its answer, C 5 ms, and one of an
//!   analyzer that is gone fails the capture; C polls on for ever.
//! - The trigger masks are those of the capture's trigger. In C they are
//!   added to those of the captures before it.

#![forbid(unsafe_code)]

pub(crate) mod protocol;
#[cfg(test)]
mod tests;

use crate::core::option::min_max_step_thresholds;
use crate::core::{
    Access, Channel, ChannelGroup, ChannelKind, Device, DeviceClass, DeviceInfo, Driver, Error,
    FirmwareDependency, Key, OptionDesc, Packet, PacketSink, Result, Trigger, TriggerMatch, Value,
    ValueList,
};
use crate::usb::{
    BulkStream, Speed, Transport, UsbDeviceInfo, UsbId, libusb_error_name, split_conn,
};
use protocol::{LOG_TARGET, Link, Masks, McuImage, McuUpload, Setup, VARIANTS, Variant};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const DRIVER: &str = "px-logic";
/// The ids of current firmware.
pub const ID: UsbId = UsbId { vendor: protocol::VID, product: protocol::PID };
/// The ids of older firmware.
pub const OLD_ID: UsbId = UsbId { vendor: protocol::OLD_VID, product: protocol::OLD_PID };
/// How long the capture's thread waits for a transfer before it looks at
/// its stop flag and at the clock.
const POLL: Duration = Duration::from_millis(20);
/// The silence, once samples are due, that fails a capture.
const SILENCE: Duration = Duration::from_secs(3);
const FIRMWARE_HINT: &str = "oxrok firmware fetch px-logic downloads it";
/// Where the firmware files come from, for `--list-firmware`.
const FIRMWARE_SOURCE: &str = "the vendor's PXView software, see docs/DEVICES.md";

/// The driver.
pub struct PxLogicDriver;

static CLASSES: [DeviceClass; 2] = [DeviceClass::LogicAnalyzer, DeviceClass::SignalGenerator];
static SCAN_OPTIONS: [Key; 1] = [Key::Conn];
/// `devopts[]`, in its order.
static DEV_OPTIONS: [OptionDesc; 10] = [
    OptionDesc::new(Key::Conn, Access::GET),
    OptionDesc::new(Key::Continuous, Access::GET_SET),
    OptionDesc::new(Key::Samplerate, Access::GET_SET_LIST),
    OptionDesc::new(Key::LimitSamples, Access::GET_SET),
    OptionDesc::new(Key::TriggerMatch, Access::LIST),
    OptionDesc::new(Key::VoltageThreshold, Access::GET_SET_LIST),
    OptionDesc::new(Key::Filter, Access::GET_SET),
    OptionDesc::new(Key::CaptureRatio, Access::GET_SET),
    OptionDesc::new(Key::ClockEdge, Access::GET_SET_LIST),
    OptionDesc::new(Key::TriggerSlope, Access::GET_SET_LIST),
];
/// `devopts_cg_pwm[]`.
static PWM_OPTIONS: [OptionDesc; 3] = [
    OptionDesc::new(Key::Enabled, Access::GET_SET),
    OptionDesc::new(Key::OutputFrequency, Access::GET_SET),
    OptionDesc::new(Key::DutyCycle, Access::GET_SET),
];
static TRIGGER_MATCHES: [TriggerMatch; 5] = [
    TriggerMatch::Zero,
    TriggerMatch::One,
    TriggerMatch::Rising,
    TriggerMatch::Falling,
    TriggerMatch::Edge,
];

/// Reads a firmware file by name.
type FirmwareReader = fn(&str) -> Result<Vec<u8>>;

fn read_firmware(name: &str) -> Result<Vec<u8>> {
    crate::core::firmware::read(name, FIRMWARE_HINT)
}

/// `usb_get_port_path()`: `BUS-PORT.PORT...`, which stays when the
/// analyzer comes back at another address.
fn port_path(d: &UsbDeviceInfo) -> String {
    let ports: Vec<String> = d.ports.iter().map(u8::to_string).collect();
    format!("{}-{}", d.bus, ports.join("."))
}

/// An MCU firmware upload this program made, by the analyzer's port.
#[derive(Clone, Debug)]
struct Upload {
    port: String,
    /// SHA-256 of the image.
    image: String,
    /// The device took the whole image and the MCU was restarted. When
    /// not, the image went out only in part and the MCU was left as it
    /// was.
    whole: bool,
    /// No open has given the FPGA its bitstream again since the restart.
    fpga_stale: bool,
}

/// The MCU uploads of this program's run. A scan keeps no device, and a
/// frontend scans again while the devices of the scan before live, so
/// what one scan did to an analyzer is kept here, not in a device.
static UPLOADS: Mutex<Vec<Upload>> = Mutex::new(Vec::new());

fn uploads() -> std::sync::MutexGuard<'static, Vec<Upload>> {
    UPLOADS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether the FPGA at `port` still has the bitstream of before an MCU
/// restart; asking marks it as given a new one.
fn take_fpga_stale(port: &str) -> bool {
    uploads().iter_mut().filter(|r| r.port == port).any(|r| std::mem::take(&mut r.fpga_stale))
}

/// What the scan learnt of an analyzer.
struct Probed {
    serial: String,
    variant: &'static Variant,
    speed: Option<Speed>,
    /// The scan uploaded MCU firmware and restarted the MCU.
    restarted: bool,
}

/// `px_logic_probe_mcu()`: the MCU's firmware version read, and when it is
/// not the driver's the image looked at, uploaded and the MCU restarted.
/// Whether it was.
fn probe_mcu(link: &mut Link, port: &str, firmware: FirmwareReader) -> Result<bool> {
    let version = link.read_reg(protocol::REG_MCU_FW_VERSION)?;
    log::info!(target: LOG_TARGET, "MCU firmware version: {version:#010x}");
    if version == protocol::MCU_FW_VERSION {
        log::info!(
            target: LOG_TARGET,
            "MCU firmware version is supported. Skip MCU programming."
        );
        return Ok(false);
    }
    log::info!(target: LOG_TARGET, "Reprogramming MCU...");
    let name = protocol::MCU_FW_NAME;
    let image = firmware(name)?;
    let sum = protocol::sha256_hex(&image);
    match protocol::check_mcu_image(&image, protocol::MCU_IMAGES) {
        McuImage::Wanted => {}
        McuImage::Other(v) => {
            log::error!(
                target: LOG_TARGET,
                "{name} is MCU firmware {v:#010x}; this driver speaks to {:#010x}. Not uploaded: get the firmware set again (docs/DEVICES.md).",
                protocol::MCU_FW_VERSION
            );
            return Err(Error::Firmware(format!("{name} is MCU firmware {v:#010x}")));
        }
        McuImage::Unknown => log::info!(
            target: LOG_TARGET,
            "{name} (SHA-256 {sum}) is no MCU firmware this driver knows; uploading it."
        ),
    }
    if uploads().iter().any(|r| r.port == port && !r.whole) {
        log::error!(
            target: LOG_TARGET,
            "An earlier scan of this program sent {name} to this analyzer only in part, and its MCU still reports firmware {version:#010x}. Not uploaded again in this run: leave the analyzer plugged in and run the program again, or recover it with the vendor's PXView (docs/DEVICES.md)."
        );
        return Err(Error::Firmware(format!(
            "{name} went out only in part at an earlier scan; not uploaded again"
        )));
    }
    if uploads().iter().any(|r| r.port == port && r.image == sum) {
        log::error!(
            target: LOG_TARGET,
            "{name} was uploaded to this analyzer and its MCU still reports firmware {version:#010x}, not {:#010x}: the file is not the firmware this driver speaks to. Not uploaded again.",
            protocol::MCU_FW_VERSION
        );
        return Err(Error::Firmware(format!(
            "{name} does not give MCU firmware {:#010x}",
            protocol::MCU_FW_VERSION
        )));
    }
    match link.program_mcu(&image)? {
        McuUpload::Whole => {}
        McuUpload::Partial { sent, total, error } => {
            // No restart: the vendor's PXView does not restart the MCU
            // after a failed upload either, as the MCU may then not come
            // back on the bus.
            uploads().push(Upload {
                port: port.to_owned(),
                image: sum,
                whole: false,
                fpga_stale: false,
            });
            let went = sent.map_or_else(|| "an unknown part".to_owned(), |n| format!("{n}"));
            log::error!(
                target: LOG_TARGET,
                "The MCU firmware upload stopped ({error}) after {went} of {total} bytes; the MCU was not restarted and its flash may hold a part of {name}. Leave the analyzer plugged in and run the program again to upload it once more. If the analyzer stops answering, unplug it, plug it in again and scan once more; if it does not come back, recover it with the vendor's PXView or its boot button (docs/DEVICES.md)."
            );
            return Err(Error::Firmware(format!(
                "{name}: the upload stopped after {went} of {total} bytes"
            )));
        }
    }
    // The MCU does not answer its restart.
    link.reset_mcu();
    uploads().push(Upload { port: port.to_owned(), image: sum, whole: true, fpga_stale: true });
    Ok(true)
}

/// `process_descriptor()` and `probe_device()` on an open analyzer: its
/// strings, the link, then with interface 0 claimed its variant and MCU
/// firmware, and the interface released. `Ok(None)` for a device that is
/// no PX Logic, which says nothing.
fn probe(
    t: Box<dyn Transport>,
    firmware: FirmwareReader,
) -> Result<Option<(Probed, Box<dyn Transport>)>> {
    let mut t = t;
    let port = port_path(t.info());
    let Ok([manufacturer, _, serial]) = t.string_indexes() else { return Ok(None) };
    match crate::usb::read_string_ascii(t.as_mut(), manufacturer) {
        Ok(m) if m == protocol::MANUFACTURER => {}
        _ => return Ok(None),
    }
    let Ok(serial) = crate::usb::read_string_ascii(t.as_mut(), serial) else { return Ok(None) };
    let speed = t.link_speed();
    match speed {
        Some(s) if s < Speed::High => {
            log::error!(target: LOG_TARGET, "USB link too slow. Avoiding this device.");
            return Err(Error::device("the USB link is too slow"));
        }
        Some(Speed::High) => log::warn!(
            target: LOG_TARGET,
            "USB running in HighSpeed mode. Expect degraded performance."
        ),
        _ => {}
    }
    t.claim_interface(protocol::INTERFACE).inspect_err(|e| {
        log::error!(
            target: LOG_TARGET,
            "probe_device: Failed to claim the main interface: {}.",
            libusb_error_name(e)
        );
    })?;
    let mut link = Link::new(t);
    let found = (|| {
        let v = link.read_reg(protocol::REG_DEV_VARIANT)?;
        let Some(variant) = VARIANTS.get(v as usize) else {
            log::warn!(target: LOG_TARGET, "px_logic_probe_variant, Unknown device variant {v}.");
            return Err(Error::device(format!("unknown device variant {v}")));
        };
        let restarted = probe_mcu(&mut link, &port, firmware)?;
        Ok(Probed { serial, variant, speed, restarted })
    })();
    let mut t = link.into_transport();
    let _ = t.release_interface(protocol::INTERFACE);
    found.map(|p| Some((p, t)))
}

/// `scan()` over the USB devices `found`: every PX Logic among them, each
/// opened with `open`, probed and closed again.
fn scan_on(
    found: Vec<UsbDeviceInfo>,
    mut open: impl FnMut(&UsbDeviceInfo) -> Result<Box<dyn Transport>>,
    firmware: FirmwareReader,
) -> Vec<PxLogicDevice> {
    let mut devices = Vec::new();
    for info in found {
        if info.id() != ID && info.id() != OLD_ID {
            continue;
        }
        let Ok(t) = open(&info) else { continue };
        match probe(t, firmware) {
            // The transport is dropped here: a scanned device holds none.
            Ok(Some((probed, _t))) => devices.push(PxLogicDevice::new(info, &probed, firmware)),
            Ok(None) => {}
            Err(e) => log::debug!(target: LOG_TARGET, "USB {}: {e}", info.conn()),
        }
    }
    devices
}

impl Driver for PxLogicDriver {
    fn id(&self) -> &'static str {
        DRIVER
    }

    fn long_name(&self) -> &'static str {
        "PX Logic"
    }

    fn scan_options(&self) -> &'static [Key] {
        &SCAN_OPTIONS
    }

    fn classes(&self) -> &'static [DeviceClass] {
        &CLASSES
    }

    /// The three files of the `px-logic` package of `oxrok-firmware-fetch`.
    fn firmware(&self) -> Vec<FirmwareDependency> {
        vec![
            FirmwareDependency::upload([protocol::MCU_FW_NAME], FIRMWARE_SOURCE)
                .note("the MCU's, uploaded when the analyzer has another version"),
            FirmwareDependency::upload(
                [protocol::FPGA_STAGE1_NAME, protocol::FPGA_STAGE2_NAME],
                FIRMWARE_SOURCE,
            )
            .note("the FPGA's two stages, uploaded after each power on"),
        ]
    }

    fn usb_claims(&self) -> Vec<crate::core::UsbClaim> {
        vec![
            crate::core::UsbClaim::ids(protocol::VID, protocol::PID, "PX", "Logic 32, Logic 16"),
            crate::core::UsbClaim::ids(
                protocol::OLD_VID,
                protocol::OLD_PID,
                "PX",
                "Logic 32 (older firmware)",
            ),
        ]
    }

    /// `scan()`: every analyzer, or with `conn=` (`VID.PID` or
    /// `BUS.ADDRESS`) those it names.
    fn scan(&self, options: &[(Key, Value)]) -> Result<Vec<Box<dyn Device>>> {
        let mut conn = None;
        for (key, value) in options {
            match key {
                Key::Conn => conn = value.as_str().map(str::to_owned),
                other => return Err(Error::UnknownKey(other.id().to_owned())),
            }
        }
        let mut found = crate::usb::list_devices()?;
        if let Some(c) = &conn {
            // As `sr_usb_find()`: any USB device may be the one named.
            match split_conn(c) {
                Ok(spec) => found.retain(|d| spec.matches(d)),
                Err(msg) => {
                    log::error!(target: "usb", "{msg}");
                    found.clear();
                }
            }
        }
        Ok(scan_on(found, crate::usb::open, read_firmware)
            .into_iter()
            .map(|d| Box::new(d) as Box<dyn Device>)
            .collect())
    }
}

/// A PWM output (`struct pwm_config`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pwm {
    enabled: bool,
    freq: f64,
    /// 0 to 1.
    duty: f64,
}

/// Settings kept between acquisitions (`struct dev_context`).
#[derive(Clone, Debug)]
struct Settings {
    streaming: bool,
    filter: bool,
    invert_clock: bool,
    threshold: f64,
    samplerate: u64,
    limit_samples: u64,
    capture_ratio: u64,
    /// An index of [`protocol::TRIGGER_SLOPES`].
    ext_slope: u32,
    pwm: [Pwm; 2],
}

/// One analyzer.
pub struct PxLogicDevice {
    info: DeviceInfo,
    usb: UsbDeviceInfo,
    variant: &'static Variant,
    speed: Option<Speed>,
    /// The scan restarted the MCU: the open waits for the analyzer to
    /// come back.
    restarted: bool,
    channels: Vec<Channel>,
    groups: Vec<ChannelGroup>,
    settings: Settings,
    trigger: Option<Trigger>,
    firmware: FirmwareReader,
    /// The transport [`PxLogicDevice::from_transport`] was given, until
    /// the open takes it. A scanned device has none.
    pending: Option<Box<dyn Transport>>,
    /// The open link; an acquisition holds it while it runs.
    link: Arc<Mutex<Option<Link>>>,
    worker: Option<Worker>,
}

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// A request that does not apply, libsigrok's `SR_ERR_NA`.
fn not_applicable() -> Error {
    Error::not_supported("not applicable")
}

impl PxLogicDevice {
    fn new(usb: UsbDeviceInfo, probed: &Probed, firmware: FirmwareReader) -> Self {
        let logic = probed.variant.channels;
        let mut channels: Vec<Channel> =
            (0..logic).map(|i| Channel::new(i, ChannelKind::Logic, i.to_string())).collect();
        let mut groups = vec![ChannelGroup::new("Logic", (0..logic).collect())];
        for i in 0..2 {
            let mut c = Channel::new(logic + i, ChannelKind::Analog, format!("P{i}"));
            c.enabled = false;
            channels.push(c);
            groups.push(ChannelGroup::new(format!("PWM{i}"), vec![logic + i]));
        }
        PxLogicDevice {
            info: DeviceInfo {
                driver: DRIVER,
                vendor: "PX".into(),
                model: probed.variant.name.into(),
                version: String::new(),
                serial: probed.serial.clone(),
                conn: Some(usb.conn()),
            },
            usb,
            variant: probed.variant,
            speed: probed.speed,
            restarted: probed.restarted,
            channels,
            groups,
            settings: Settings {
                streaming: false,
                filter: false,
                invert_clock: false,
                threshold: protocol::VREF_DEFAULT,
                samplerate: 0,
                limit_samples: 0,
                capture_ratio: 0,
                ext_slope: 0,
                pwm: [Pwm { enabled: false, freq: 0.0, duty: 0.0 }; 2],
            },
            trigger: None,
            firmware,
            pending: None,
            link: Arc::new(Mutex::new(None)),
            worker: None,
        }
    }

    /// A device on an open transport, probed as the scan probes one; the
    /// open takes the transport. For a replayed recording, and the tests.
    pub fn from_transport(transport: Box<dyn Transport>) -> Result<Self> {
        Self::on_transport(transport, read_firmware)
    }

    fn on_transport(transport: Box<dyn Transport>, firmware: FirmwareReader) -> Result<Self> {
        let usb = transport.info().clone();
        let Some((probed, t)) = probe(transport, firmware)? else {
            return Err(Error::arg("not a PX Logic"));
        };
        let mut dev = Self::new(usb, &probed, firmware);
        dev.pending = Some(t);
        Ok(dev)
    }

    /// The group `name` stands for: `None` for the device, `Some(None)`
    /// for `Logic`, `Some(Some(i))` for a PWM output.
    #[allow(clippy::option_option)]
    fn group(&self, name: Option<&str>) -> Result<Option<Option<usize>>> {
        let Some(name) = name else { return Ok(None) };
        match self.groups.iter().position(|g| g.name == name) {
            Some(0) => Ok(Some(None)),
            Some(i) => Ok(Some(Some(i - 1))),
            None => Err(Error::ChannelGroup(name.to_owned())),
        }
    }

    /// `conf_compute_channel_config()`: the mask of the enabled logic
    /// channels.
    fn channel_mask(&self) -> u32 {
        self.channels
            .iter()
            .filter(|c| c.kind == ChannelKind::Logic && c.enabled && c.index < 32)
            .fold(0, |m, c| m | 1 << c.index)
    }

    /// `conf_compute_trigger()`: every stage's matches on enabled logic
    /// channels, in one set of masks.
    fn trigger_masks(&self) -> Masks {
        let mut m = Masks::default();
        let enabled = self.channel_mask();
        for c in self.trigger.iter().flat_map(|t| &t.stages).flat_map(|s| &s.conditions) {
            if c.channel >= 32 || enabled >> c.channel & 1 == 0 {
                continue;
            }
            let bit = 1 << c.channel;
            match c.matches {
                TriggerMatch::One => m.high |= bit,
                TriggerMatch::Zero => m.low |= bit,
                TriggerMatch::Rising => m.rising |= bit,
                TriggerMatch::Falling => m.falling |= bit,
                TriggerMatch::Edge => {
                    m.rising |= bit;
                    m.falling |= bit;
                }
                _ => {}
            }
        }
        m
    }

    /// `px_logic_send_config_pwm()` when the device is open.
    fn write_pwm(&self, index: usize) -> Result<()> {
        let pwm = self.settings.pwm[index];
        let mut slot = self.link.lock().expect("link lock");
        let Some(link) = slot.as_mut() else {
            return if self.worker.is_some() { Err(Error::Busy) } else { Ok(()) };
        };
        let Some((period, duty)) = protocol::compute_pwm(protocol::FPGA_F_PWM, pwm.freq, pwm.duty)
        else {
            log::error!(target: LOG_TARGET, "PWM frequency shall not be 0.");
            log::error!(
                target: LOG_TARGET,
                "PWM channel {index} contains invalid configuration"
            );
            return Err(Error::arg("the PWM frequency is 0"));
        };
        link.send_pwm(index, pwm.enabled, period, duty)
    }

    /// The analyzer the scan found, opened: at its port, under either
    /// pair of ids, as it comes back from an MCU restart at another
    /// address and with the new firmware's ids.
    fn find(&self) -> Result<Box<dyn Transport>> {
        let found = crate::usb::find_devices(&[ID, OLD_ID])?;
        let same = |d: &&UsbDeviceInfo| {
            d.bus == self.usb.bus
                && if d.ports.is_empty() || self.usb.ports.is_empty() {
                    d.address == self.usb.address
                } else {
                    d.ports == self.usb.ports
                }
        };
        let d = found.iter().find(same).ok_or(Error::Disconnected)?;
        crate::usb::open(d)
    }

    /// `dev_open()`'s wait: the analyzer looked for every 200 ms, 25
    /// times, after the scan restarted its MCU.
    fn reappear(&self) -> Result<Box<dyn Transport>> {
        log::info!(target: LOG_TARGET, "Waiting for device to reappear...");
        for _ in 0..protocol::MCU_CHECK_COUNT {
            if let Ok(t) = self.find() {
                log::info!(target: LOG_TARGET, "Device reappeared.");
                return Ok(t);
            }
            std::thread::sleep(protocol::MCU_CHECK_PERIOD);
        }
        log::error!(target: LOG_TARGET, "Timeout waiting for device.");
        Err(Error::Timeout)
    }

    /// `px_logic_probe_fpga()`: the two stages uploaded unless the FPGA's
    /// registers read as a running bitstream's, then the wait for them to.
    fn probe_fpga(&self, link: &mut Link, reprogram: bool) -> Result<()> {
        if !reprogram && link.fpga_sane() {
            log::info!(
                target: LOG_TARGET,
                "FPGA register config is sane. Skip FPGA initialization."
            );
            return Ok(());
        }
        log::info!(target: LOG_TARGET, "Initializing FPGA...");
        for (name, sum) in protocol::FPGA_IMAGES {
            let image = (self.firmware)(name)?;
            if protocol::sha256_hex(&image) != *sum {
                log::info!(
                    target: LOG_TARGET,
                    "{name} is no bitstream this driver knows; uploading it."
                );
            }
            link.program_fpga(name, &image)?;
        }
        for _ in 0..protocol::FPGA_CHECK_COUNT {
            if link.fpga_sane() {
                return Ok(());
            }
            std::thread::sleep(protocol::FPGA_CHECK_PERIOD);
        }
        log::error!(target: LOG_TARGET, "FPGA initialization never completes.");
        Err(Error::Timeout)
    }

    /// `px_logic_send_config()`'s values: the capture as the analyzer
    /// will be told.
    fn capture(&self) -> Result<Capture> {
        let s = &self.settings;
        let mask = self.channel_mask();
        let n = mask.count_ones();
        if n == 0 {
            return Err(Error::arg("no logic channel is enabled"));
        }
        let superspeed = self.speed.is_some_and(|s| s >= Speed::Super);
        let buf_size = protocol::buf_size(superspeed, s.samplerate, n);
        log::trace!(target: LOG_TARGET, "Computed buffer size is {buf_size} bytes");
        let (clk_conf, clk_div) =
            protocol::sampler_clock(s.samplerate, s.invert_clock).map_err(|msg| {
                log::error!(target: LOG_TARGET, "{msg}");
                Error::Arg(msg)
            })?;
        let trigger = self.trigger_masks();
        let setup = Setup {
            threshold: s.threshold,
            streaming: s.streaming,
            filter: s.filter,
            buf_size,
            limit: s.limit_samples,
            ext_slope: s.ext_slope,
            clk_conf,
            clk_div,
            mask,
            prepend: protocol::prepend(
                self.variant.depth,
                s.capture_ratio,
                s.limit_samples,
                n,
                s.streaming,
            ),
            trigger,
        };
        Ok(Capture {
            setup,
            width: protocol::sample_width(mask),
            skip_trigger: trigger.is_empty() && s.ext_slope == 0,
        })
    }
}

impl Device for PxLogicDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn classes(&self) -> &[DeviceClass] {
        &CLASSES
    }

    fn channels(&self) -> &[Channel] {
        &self.channels
    }

    fn channel_groups(&self) -> &[ChannelGroup] {
        &self.groups
    }

    fn enable_channel(&mut self, pos: usize, enabled: bool) -> Result<()> {
        let c = self.channels.get_mut(pos).ok_or_else(|| Error::arg("no such channel"))?;
        c.enabled = enabled;
        Ok(())
    }

    fn rename_channel(&mut self, pos: usize, name: &str) -> Result<()> {
        let c = self.channels.get_mut(pos).ok_or_else(|| Error::arg("no such channel"))?;
        name.clone_into(&mut c.name);
        Ok(())
    }

    fn options(&self, group: Option<&str>) -> Result<Vec<OptionDesc>> {
        match self.group(group)? {
            None => Ok(DEV_OPTIONS.to_vec()),
            Some(None) => Err(not_applicable()),
            Some(Some(_)) => Ok(PWM_OPTIONS.to_vec()),
        }
    }

    fn get(&self, key: &Key, group: Option<&str>) -> Result<Value> {
        let s = &self.settings;
        Ok(match (self.group(group)?, key) {
            (Some(Some(i)), Key::Enabled) => Value::Bool(s.pwm[i].enabled),
            (Some(Some(i)), Key::OutputFrequency) => Value::F64(s.pwm[i].freq),
            (Some(Some(i)), Key::DutyCycle) => Value::F64(s.pwm[i].duty * 100.0),
            (Some(_), _) => return Err(not_applicable()),
            (None, Key::Conn) => Value::Str(self.usb.conn()),
            (None, Key::Continuous) => Value::Bool(s.streaming),
            (None, Key::Filter) => Value::Bool(s.filter),
            (None, Key::Samplerate) => Value::U64(s.samplerate),
            (None, Key::LimitSamples) => Value::U64(s.limit_samples),
            (None, Key::VoltageThreshold) => Value::RangeF64(s.threshold, s.threshold),
            (None, Key::CaptureRatio) => Value::U64(s.capture_ratio),
            (None, Key::ClockEdge) => {
                Value::Str(protocol::CLOCK_EDGES[usize::from(s.invert_clock)].to_owned())
            }
            (None, Key::TriggerSlope) => {
                Value::Str(protocol::TRIGGER_SLOPES[s.ext_slope as usize].to_owned())
            }
            (None, other) => return Err(Error::UnknownKey(other.id().to_owned())),
        })
    }

    fn set(&mut self, key: &Key, value: &Value, group: Option<&str>) -> Result<()> {
        let bad = || Error::Arg(format!("invalid value for {}", key.id()));
        match (self.group(group)?, key) {
            (Some(Some(i)), Key::Enabled | Key::OutputFrequency | Key::DutyCycle) => {
                if self.link.lock().expect("link lock").is_none() && self.worker.is_some() {
                    return Err(Error::Busy);
                }
                let pwm = &mut self.settings.pwm[i];
                match key {
                    Key::Enabled => pwm.enabled = value.as_bool().ok_or_else(bad)?,
                    Key::OutputFrequency => pwm.freq = value.as_f64().ok_or_else(bad)?,
                    _ => pwm.duty = value.as_f64().ok_or_else(bad)? / 100.0,
                }
                return self.write_pwm(i);
            }
            (Some(_), _) => return Err(not_applicable()),
            (None, Key::Continuous) => self.settings.streaming = value.as_bool().ok_or_else(bad)?,
            (None, Key::Filter) => self.settings.filter = value.as_bool().ok_or_else(bad)?,
            (None, Key::Samplerate) => {
                let rate = value.as_u64().ok_or_else(bad)?;
                // The C driver's message, which it has for the start.
                protocol::sampler_clock(rate, false).map_err(|msg| {
                    log::error!(target: LOG_TARGET, "{msg}");
                    Error::Arg(msg)
                })?;
                self.settings.samplerate = rate;
            }
            (None, Key::LimitSamples) => {
                self.settings.limit_samples = value.as_u64().ok_or_else(bad)?;
            }
            (None, Key::VoltageThreshold) => {
                let Value::RangeF64(low, _high) = *value else { return Err(bad()) };
                if !(0.0..=protocol::VREF_REACH).contains(&low) {
                    return Err(Error::arg("voltage_threshold is 0 to 6.668 V"));
                }
                // The lower of the two, as in C.
                self.settings.threshold = low;
            }
            (None, Key::CaptureRatio) => {
                let ratio = value.as_u64().ok_or_else(bad)?;
                if ratio > 100 {
                    return Err(bad());
                }
                self.settings.capture_ratio = ratio;
            }
            (None, Key::ClockEdge) => {
                let name = value.as_str().ok_or_else(bad)?;
                let i = protocol::CLOCK_EDGES.iter().position(|e| *e == name).ok_or_else(bad)?;
                self.settings.invert_clock = i == 1;
            }
            (None, Key::TriggerSlope) => {
                let name = value.as_str().ok_or_else(bad)?;
                let i = protocol::TRIGGER_SLOPES.iter().position(|e| *e == name).ok_or_else(bad)?;
                self.settings.ext_slope = i as u32;
            }
            (None, other) => return Err(Error::UnknownKey(other.id().to_owned())),
        }
        Ok(())
    }

    fn list(&self, key: &Key, group: Option<&str>) -> Result<ValueList> {
        if self.group(group)?.is_some() {
            return Err(not_applicable());
        }
        let strings = |l: &[&str]| ValueList::Str(l.iter().map(|s| (*s).to_owned()).collect());
        Ok(match key {
            Key::Samplerate => ValueList::U64(protocol::SAMPLERATES[..self.variant.rates].to_vec()),
            Key::TriggerMatch => ValueList::TriggerMatches(TRIGGER_MATCHES.to_vec()),
            Key::VoltageThreshold => ValueList::RangeF64(min_max_step_thresholds(
                protocol::VREF_MIN,
                protocol::VREF_MAX,
                protocol::VREF_STEP,
            )),
            Key::ClockEdge => strings(&protocol::CLOCK_EDGES),
            Key::TriggerSlope => strings(&protocol::TRIGGER_SLOPES),
            other => return Err(Error::UnknownKey(other.id().to_owned())),
        })
    }

    /// `dev_open()`: the analyzer found again at its port, waited for
    /// when the scan restarted its MCU, interface 0 claimed, the FPGA
    /// given its bitstream when it runs none, and the settings read.
    fn open(&mut self) -> Result<()> {
        if self.link.lock().expect("link lock").is_some() {
            return Ok(());
        }
        let mut t = match self.pending.take() {
            Some(t) => t,
            None if self.restarted => self.reappear()?,
            None => self.find().inspect_err(|_| {
                log::error!(target: LOG_TARGET, "Unable to open device.");
            })?,
        };
        t.claim_interface(protocol::INTERFACE).inspect_err(|e| match e {
            Error::Busy => log::error!(
                target: LOG_TARGET,
                "Unable to claim USB interface. Another program or driver has already claimed it."
            ),
            Error::Disconnected => {
                log::error!(target: LOG_TARGET, "Device has been disconnected.");
            }
            e => log::error!(
                target: LOG_TARGET,
                "Unable to claim interface: {}.",
                libusb_error_name(e)
            ),
        })?;
        // Where and how fast it is now: both may differ from the scan's.
        self.usb = t.info().clone();
        self.info.conn = Some(self.usb.conn());
        self.speed = t.link_speed().or(self.speed);
        let stale = take_fpga_stale(&port_path(&self.usb));
        let reprogram = std::mem::take(&mut self.restarted) || stale;
        let mut link = Link::new(t);
        self.probe_fpga(&mut link, reprogram)?;
        let r = link.receive_config()?;
        let s = &mut self.settings;
        s.samplerate = r.samplerate;
        s.invert_clock = r.invert_clock;
        s.limit_samples = r.limit;
        s.streaming = r.streaming;
        s.filter = r.filter;
        for (pwm, (enabled, freq, duty)) in s.pwm.iter_mut().zip(r.pwm) {
            *pwm = Pwm { enabled, freq, duty };
        }
        if let Some(slope) = r.ext_slope {
            s.ext_slope = slope;
        }
        *self.link.lock().expect("link lock") = Some(link);
        Ok(())
    }

    fn close(&mut self) -> Result<()> {
        self.stop()?;
        self.pending = None;
        if let Some(link) = self.link.lock().expect("link lock").take() {
            log::info!(
                target: LOG_TARGET,
                "Closing device on {} (logical) / {} (physical) interface {}.",
                self.usb.conn(),
                port_path(&self.usb),
                protocol::INTERFACE
            );
            let mut t = link.into_transport();
            let _ = t.release_interface(protocol::INTERFACE);
        }
        Ok(())
    }

    fn set_trigger(&mut self, trigger: Option<Trigger>) -> Result<()> {
        if let Some(t) = &trigger {
            t.check(&self.trigger_features())?;
        }
        self.trigger = trigger;
        Ok(())
    }

    /// `px_logic_acquisition_start()`: the settings written, then `STOP`
    /// 0, and a thread that waits for the trigger and takes the samples.
    fn start(&mut self, sink: PacketSink) -> Result<()> {
        if self.worker.is_some() {
            return Err(Error::Busy);
        }
        let capture = self.capture()?;
        let Some(mut link) = self.link.lock().expect("link lock").take() else {
            return Err(Error::device("device is not open"));
        };
        if let Err(e) = capture.arm(&mut link) {
            *self.link.lock().expect("link lock") = Some(link);
            return Err(e);
        }
        let slot = Arc::clone(&self.link);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = Arc::clone(&stop);
        // A stop or a close joins the thread, which must not wait on a
        // queue nobody reads.
        let sink = sink.stopped_by(&stop);
        let handle = std::thread::Builder::new()
            .name("px-logic acquisition".into())
            .spawn(move || {
                let outcome = capture.run(&mut link, &sink, &stop2);
                *slot.lock().expect("link lock") = Some(link);
                sink.end(outcome);
            })
            .map_err(Error::Io)?;
        self.worker = Some(Worker { stop, handle });
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        if let Some(w) = self.worker.take() {
            w.stop.store(true, Ordering::SeqCst);
            let _ = w.handle.join();
        }
        Ok(())
    }
}

/// One acquisition (`struct capture_ctx`).
struct Capture {
    setup: Setup,
    /// Bytes of a sample.
    width: usize,
    /// No trigger is set: no marker is sent.
    skip_trigger: bool,
}

impl Capture {
    /// `px_logic_send_config()` and the `STOP` 0 after it.
    fn arm(&self, link: &mut Link) -> Result<()> {
        for (address, value) in self.setup.writes() {
            link.write_reg(address, value)?;
        }
        log::info!(
            target: LOG_TARGET,
            "Highest channel is {}",
            31 - self.setup.mask.leading_zeros() as i32
        );
        log::info!(target: LOG_TARGET, "Use sample width of {}", self.width);
        link.write_reg(protocol::REG_STOP, 0)?;
        log::info!(
            target: LOG_TARGET,
            "px_logic_acquisition_start: Transferring capture state to WAIT_TRIGGER."
        );
        Ok(())
    }

    /// `cap_top_event_handler()`: the trigger waited for, then the
    /// samples until the limit.
    fn run(&self, link: &mut Link, sink: &PacketSink, stop: &AtomicBool) -> Result<()> {
        // CAP_STATE_WAIT_TRIGGER. A failed poll is tried again, as in C,
        // but not on an analyzer that is gone, which C polls for ever.
        let pos_real = loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            let status = link.trigger_status();
            if let Err(Error::Disconnected) = status {
                return Err(Error::Disconnected);
            }
            if let Ok(s) = status {
                log::trace!(target: LOG_TARGET, "Sample tick {}", s.sample_offset);
                if s.pos_real != 0 {
                    log::info!(
                        target: LOG_TARGET,
                        "Triggered after {} samples, point at {}, trigger status {:#010x}. Transferring capture state to SAMPLE_XFER.",
                        s.sample_offset,
                        s.pos_real,
                        s.activated
                    );
                    break u64::from(s.pos_real);
                }
            }
            std::thread::sleep(protocol::POLL_INTERVAL);
        };
        sink.send(Packet::header());
        let _ = link.transport().clear_halt(protocol::EP_SAMPLES);
        let mut stream = link
            .transport()
            .bulk_in_stream(protocol::EP_SAMPLES, self.setup.buf_size as usize, protocol::NUM_XFERS)
            .inspect_err(|e| {
                log::error!(
                    target: LOG_TARGET,
                    "Failed to submit transfer 0: {}",
                    libusb_error_name(e)
                );
            })?;
        let outcome = self.take(stream.as_mut(), pos_real, sink, stop);
        // The transfers in flight are cancelled with the stream; the
        // analyzer is told nothing, as in C.
        drop(stream);
        outcome
    }

    /// `CAP_STATE_SAMPLE_XFER`: `xfer_sample_event()` and `cap_send()`.
    fn take(
        &self,
        stream: &mut dyn BulkStream,
        pos_real: u64,
        sink: &PacketSink,
        stop: &AtomicBool,
    ) -> Result<()> {
        let frame = self.setup.mask.count_ones() as usize * 8;
        let limit = self.setup.limit;
        let mut sent = 0u64;
        let mut last = Instant::now();
        let mut samples = Vec::new();
        loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            let data = match stream.next(POLL) {
                Ok(d) if d.is_empty() => continue,
                Ok(d) => d,
                Err(Error::Timeout) => {
                    if last.elapsed() >= SILENCE {
                        log::error!(
                            target: LOG_TARGET,
                            "No samples for {} s, {sent} of {limit} taken.",
                            SILENCE.as_secs()
                        );
                        return Err(Error::device(format!(
                            "no samples for {} s, {sent} of {limit} taken",
                            SILENCE.as_secs()
                        )));
                    }
                    continue;
                }
                Err(e) => {
                    let status = match &e {
                        Error::Disconnected => "LIBUSB_TRANSFER_NO_DEVICE",
                        Error::Device(m) if m.contains("stalled") => "LIBUSB_TRANSFER_STALL",
                        _ => "LIBUSB_TRANSFER_ERROR",
                    };
                    log::error!(
                        target: LOG_TARGET,
                        "Unrecoverable status {status}. Aborting session."
                    );
                    return Err(e);
                }
            };
            last = Instant::now();
            if data.len() % frame != 0 {
                log::error!(target: LOG_TARGET, "Misaligned samples. Aborting session.");
                return Err(Error::device("a sample transfer that holds part of a frame"));
            }
            samples.clear();
            protocol::transpose(&data, self.setup.mask, self.width, &mut samples);
            let n = (data.len() / frame * 64) as u64;
            let next = sent + n;
            let mut rest = samples.as_slice();
            if !self.skip_trigger && pos_real >= sent && pos_real < next {
                log::info!(target: LOG_TARGET, "Trigger point hit. Sending trigger info.");
                let (before, after) = rest.split_at((pos_real - sent) as usize * self.width);
                if !before.is_empty() && !sink.send(Packet::logic(self.width, before.to_vec())) {
                    return Ok(());
                }
                sink.send(Packet::Trigger);
                rest = after;
            }
            if !sink.send(Packet::logic(self.width, rest.to_vec())) {
                return Ok(());
            }
            sent = next;
            if limit != 0 && sent >= limit {
                log::info!(
                    target: LOG_TARGET,
                    "Got enough samples. Transferring capture state to HALT."
                );
                return Ok(());
            }
        }
    }
}
