// Counterpart in sigrok:
//   libsigrok/src/hardware/logic-boole-16/api.c,
//   libsigrok/src/hardware/logic-boole-16/protocol.c (the acquisition),
//   Copyright (C) 2026 Michael Walker
//   (libsigrok 95003926).
// This file is a port of the sigrok counterpart, GPL-3.0-or-later like it.

//! logic-boole-16: the Near Field Supply Logic Boole 16, a 16-channel
//! logic analyzer of 200 MS/s with a trigger in its FPGA and a threshold
//! for each pod of eight inputs. A Cypress FX3 in front of a Spartan-6.
//!
//! The driver is not in sigrok. Its counterpart is the one the board's
//! maker wrote, which oxrok's oracle carries (`oxrok/libsigrok`,
//! `src/hardware/logic-boole-16`); the protocol is summarised in
//! [`protocol`]. The board keeps nothing without power and needs two
//! files (`docs/DEVICES.md`): the FX3's firmware, loaded by the scan into
//! a board that still runs the boot loader of the FX3's ROM, and the
//! FPGA's design, loaded by the open when the FPGA holds none.
//!
//! Both of the board's ids are Infineon's: `04b4:00f3` is the boot loader
//! of every FX3, and `04b4:00f1` the id of the SDK's examples, so on the
//! second the scan also asks for the manufacturer and product strings.
//!
//! The scan, the open and a capture send what the C driver sends, in its
//! order: of the emulator's 128 cases (`tools/emu/logic-boole-16.sh`),
//! 127 ran under both tools on 2026-12-30 with the same output and
//! transactions, but for the differences below. No board has run it. Where this driver
//! differs from the C driver by intent:
//!
//! - The firmware is loaded only by a scan that names the driver
//!   (`-d logic-boole-16`). A scan of every driver that meets an FX3's
//!   boot loader says so and leaves it: it may be anybody's FX3, and the
//!   C driver writes to each one it sees.
//! - The scan opens a board once, where C opens it for its strings and
//!   again for its status, and like C's keeps nothing open.
//! - With `conn=`, a board that returns from the firmware load is told
//!   from every board that was there before. The C driver only remembers
//!   those the `conn` named, and takes another board for the returning
//!   one.
//! - A trigger of more than four stages is refused when it is set, and
//!   one of two edges in a stage, or of more stages than the design has,
//!   before the capture's first request (`check_capture`). The C driver
//!   refuses each when the capture starts, after it has read the status
//!   and the registers.
//! - A samplerate keeps the divider of the rate that was asked for. The C
//!   driver keeps the rate cut to whole hertz and works the divider out
//!   again from it at each start, so its slow rates get slower from
//!   capture to capture (31 Hz asked for: 30, 29, 28).
//! - A threshold cannot be set during a capture: the capture's thread has
//!   the board. The C driver writes it between the capture's requests.
//! - A capture whose read fails, whose board leaves USB, or whose RUN
//!   cannot be lowered, is a failed capture. The C driver logs the first
//!   two, drops the data that comes after any of them, and ends as any
//!   other.
//! - The capture's requests come from one thread, so a status poll never
//!   runs while a read's data is taken, and the reads still queued at the
//!   end are called off at once, where C waits for each to come back.

#![forbid(unsafe_code)]

pub(crate) mod protocol;

use crate::core::trigger::TriggerFeatures;
use crate::core::{
    Access, Channel, ChannelGroup, ChannelKind, Device, DeviceClass, DeviceInfo, Driver, Error,
    FirmwareDependency, Key, OptionDesc, Packet, PacketSink, Result, Trigger, TriggerMatch, Value,
    ValueList,
};
use crate::usb::{BulkStream, Transport, UsbDeviceInfo, UsbId, libusb_error_name, split_conn};
use protocol::{Design, Feed, Image, Link, Plan, Revision, Stream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const DRIVER: &str = "logic-boole-16";
/// What every log line of the driver is printed under.
pub(crate) const LOG_TARGET: &str = DRIVER;
/// The ids of the board with its firmware.
pub const ID: UsbId = UsbId { vendor: protocol::VID, product: protocol::PID };
/// The ids of the boot loader in the FX3's ROM.
pub const BOOT_ID: UsbId = UsbId { vendor: protocol::VID_BOOT, product: protocol::PID_BOOT };
/// The environment's name for the board's revision, as the board's own
/// software has it: for a board whose mark the firmware cannot read.
const REVISION_ENV: &str = "LOGICBOOLE_BOARD";
const FIRMWARE_HINT: &str = "from the board's releases, see docs/DEVICES.md";
/// Where the files come from, for `--list-firmware`.
const FIRMWARE_SOURCE: &str =
    "the releases of https://github.com/mgwalkerjr95/logic-boole-16, see docs/DEVICES.md";

/// The driver.
pub struct LogicBoole16Driver;

static CLASSES: [DeviceClass; 1] = [DeviceClass::LogicAnalyzer];
static SCAN_OPTIONS: [Key; 1] = [Key::Conn];
/// `devopts[]`, in its order.
static DEV_OPTIONS: [OptionDesc; 8] = [
    OptionDesc::new(Key::Continuous, Access::NONE),
    OptionDesc::new(Key::LimitSamples, Access::GET_SET),
    OptionDesc::new(Key::LimitMsec, Access::GET_SET),
    OptionDesc::new(Key::Conn, Access::GET),
    OptionDesc::new(Key::Samplerate, Access::GET_SET_LIST),
    OptionDesc::new(Key::VoltageThreshold, Access::GET_SET_LIST),
    OptionDesc::new(Key::TriggerMatch, Access::LIST),
    OptionDesc::new(Key::CaptureRatio, Access::GET_SET),
];
/// `devopts_cg[]`: each pod of eight inputs has a threshold of its own.
static POD_OPTIONS: [OptionDesc; 1] =
    [OptionDesc::new(Key::VoltageThreshold, Access::GET_SET_LIST)];
static TRIGGER_MATCHES: [TriggerMatch; 5] = [
    TriggerMatch::Zero,
    TriggerMatch::One,
    TriggerMatch::Rising,
    TriggerMatch::Falling,
    TriggerMatch::Edge,
];
const POD_NAMES: [&str; protocol::NUM_PODS] = ["A", "B"];
const TRIGGER_FEATURES: TriggerFeatures = TriggerFeatures {
    count: false,
    consecutive: false,
    duration: false,
    pulse: false,
    range: false,
    or: false,
    and: false,
    max_stages: protocol::MAX_STAGES,
    holdoff: false,
};

/// Reads a firmware file by name.
type FirmwareReader = fn(&str) -> Result<Vec<u8>>;

fn read_firmware(name: &str) -> Result<Vec<u8>> {
    crate::core::firmware::read(name, FIRMWARE_HINT)
}

/// A file of at most `max` bytes, as `sr_resource_load()` takes it.
fn read_sized(firmware: FirmwareReader, name: &str, max: usize) -> Result<Vec<u8>> {
    let data = firmware(name)?;
    if data.len() > max {
        log::error!(
            target: LOG_TARGET,
            "Size {} of '{name}' exceeds limit {max}.",
            data.len()
        );
        return Err(Error::Firmware(format!("{name} is larger than {max} bytes")));
    }
    Ok(data)
}

/// `usb_get_port_path()`: `BUS-PORT.PORT...`, which stays when the board
/// comes back at another address.
fn port_path(d: &UsbDeviceInfo) -> String {
    let ports: Vec<String> = d.ports.iter().map(u8::to_string).collect();
    format!("{}-{}", d.bus, ports.join("."))
}

/// What a scan needs of the computer, so that a test can stand in for it.
pub(crate) struct Host<'a> {
    /// Opens a USB device.
    pub open: &'a mut dyn FnMut(&UsbDeviceInfo) -> Result<Box<dyn Transport>>,
    /// The USB devices there are now.
    pub list: &'a mut dyn FnMut() -> Vec<UsbDeviceInfo>,
    pub firmware: FirmwareReader,
    /// The revision named in the environment, if any.
    pub revision: Option<String>,
    pub pause: fn(Duration),
}

/// `lb16_upload_firmware()`: the firmware loaded into an FX3 that runs
/// the boot loader in its ROM. A bad file fails before the FX3 is
/// touched.
fn upload(info: &UsbDeviceInfo, host: &mut Host) -> Result<()> {
    let img = read_sized(host.firmware, protocol::FIRMWARE, protocol::FIRMWARE_SIZE_MAX)?;
    let image = Image::parse(&img)?;
    let t = (host.open)(info).inspect_err(|e| {
        log::error!(target: LOG_TARGET, "Failed to open the device: {}.", libusb_error_name(e));
    })?;
    Link::new(t).upload_firmware(&img, &image)
}

/// The scan of the USB devices `present`, of which `conn` names some: each
/// board opened for its strings, its status and its revision, and closed
/// again. Nothing stays claimed or open, so a rescan while a scanned
/// device is kept finds the board again.
///
/// A board that runs its firmware is taken as it is. One that still runs
/// the boot loader in the FX3's ROM is given the firmware when `load`
/// says so: it then leaves USB and comes back under the firmware's ids,
/// and not where it was (the boot loader is a USB 2 device, the firmware
/// a USB 3 one, and on Linux those are two buses). So a board that was
/// not there before is one of them.
pub(crate) fn scan_on(
    conn: Option<&str>,
    present: &[UsbDeviceInfo],
    load: bool,
    host: &mut Host,
) -> Vec<Box<dyn Device>> {
    // As `sr_usb_find()`: any USB device may be the one named.
    let spec = match conn.map(split_conn) {
        None => None,
        Some(Ok(spec)) => Some(spec),
        Some(Err(msg)) => {
            log::error!(target: "usb", "{msg}");
            return Vec::new();
        }
    };
    // Where a board is: its address, and its port, since Windows gives
    // every device bus 0 and address 0.
    let place = |d: &UsbDeviceInfo| (d.bus, d.address, d.ports.clone());
    let mut seen: Vec<_> = present.iter().filter(|d| d.id() == ID).map(place).collect();
    let mut devices: Vec<Box<dyn Device>> = Vec::new();
    let mut loading = 0usize;
    let named = host.revision.clone();
    let firmware = host.firmware;
    let take = |info: &UsbDeviceInfo, host: &mut Host| -> Option<Box<dyn Device>> {
        let mut t = match (host.open)(info) {
            Ok(t) => t,
            Err(e) => {
                log::debug!(target: LOG_TARGET, "Failed to open device on {}: {e}", info.conn());
                return None;
            }
        };
        match LogicBoole16Device::probe(t.as_mut(), firmware, named.as_deref()) {
            Ok(mut dev) => {
                // The listed device, which the open can open again (a
                // replay's transport knows no handle).
                dev.usb = info.clone();
                Some(Box::new(dev))
            }
            Err(e) => {
                log::debug!(target: LOG_TARGET, "Device on {}: {e}", info.conn());
                None
            }
        }
    };
    for info in present.iter().filter(|d| spec.as_ref().is_none_or(|s| s.matches(d))) {
        if info.id() == ID {
            devices.extend(take(info, host));
        } else if info.id() == BOOT_ID && !load {
            log::info!(
                target: LOG_TARGET,
                "An FX3 waits for firmware at {}. If it is a Logic Boole 16, a scan that names the driver loads it: -d {DRIVER}.",
                port_path(info)
            );
        } else if info.id() == BOOT_ID {
            log::info!(
                target: LOG_TARGET,
                "An FX3 waits for firmware at {}: loading {}.",
                port_path(info),
                protocol::FIRMWARE
            );
            if upload(info, host).is_err() {
                log::error!(
                    target: LOG_TARGET,
                    "The firmware could not be loaded: is {} installed?",
                    protocol::FIRMWARE
                );
                continue;
            }
            loading += 1;
        }
    }
    if loading != 0 {
        (host.pause)(protocol::RENUM_GONE);
    }
    for _ in 0..protocol::RENUM_ROUNDS {
        if loading == 0 {
            break;
        }
        for info in (host.list)() {
            if loading == 0 {
                break;
            }
            if info.id() != ID || seen.contains(&place(&info)) {
                continue;
            }
            // It may not be ready to be opened yet: then the next round
            // tries again.
            if let Some(dev) = take(&info, host) {
                devices.push(dev);
                seen.push(place(&info));
                loading -= 1;
            }
        }
        if loading != 0 {
            (host.pause)(protocol::RENUM_ROUND);
        }
    }
    if loading != 0 {
        log::error!(
            target: LOG_TARGET,
            "The firmware did not appear on USB: unplug the board and plug it in again."
        );
    }
    devices
}

impl LogicBoole16Driver {
    /// `scan()`: every board, or with `conn=` (`VID.PID` or
    /// `BUS.ADDRESS`) those it names.
    fn scan_with(options: &[(Key, Value)], load: bool) -> Result<Vec<Box<dyn Device>>> {
        let mut conn = None;
        for (key, value) in options {
            match key {
                Key::Conn => conn = value.as_str().map(str::to_owned),
                other => return Err(Error::UnknownKey(other.id().to_owned())),
            }
        }
        let present = crate::usb::list_devices()?;
        let mut host = Host {
            open: &mut |d| crate::usb::open(d),
            list: &mut || crate::usb::list_devices().unwrap_or_default(),
            firmware: read_firmware,
            revision: std::env::var(REVISION_ENV).ok(),
            pause: std::thread::sleep,
        };
        Ok(scan_on(conn.as_deref(), &present, load, &mut host))
    }
}

impl Driver for LogicBoole16Driver {
    fn id(&self) -> &'static str {
        DRIVER
    }

    fn long_name(&self) -> &'static str {
        "Near Field Supply Logic Boole 16"
    }

    fn scan_options(&self) -> &'static [Key] {
        &SCAN_OPTIONS
    }

    fn classes(&self) -> &'static [DeviceClass] {
        &CLASSES
    }

    /// The two files, once the registry of `oxrok-firmware-fetch` has the
    /// package that says where they come from (`tests/firmware_sources.rs`
    /// wants a source for every file a driver names). Until then
    /// `docs/DEVICES.md` is where they are named.
    fn firmware(&self) -> Vec<FirmwareDependency> {
        if crate::core::firmware::fetch::package(DRIVER).is_none() {
            return Vec::new();
        }
        vec![
            FirmwareDependency::upload([protocol::FIRMWARE], FIRMWARE_SOURCE)
                .note("the FX3's, loaded by a scan that names the driver"),
            FirmwareDependency::upload([protocol::BITSTREAM], FIRMWARE_SOURCE)
                .note("the FPGA's design, loaded after each power on"),
        ]
    }

    fn usb_claims(&self) -> Vec<crate::core::UsbClaim> {
        vec![
            crate::core::UsbClaim::id(ID, "Near Field Supply", "Logic Boole 16"),
            crate::core::UsbClaim::id(
                BOOT_ID,
                "Near Field Supply",
                "Logic Boole 16 (the FX3's boot loader)",
            ),
        ]
    }

    fn scan(&self, options: &[(Key, Value)]) -> Result<Vec<Box<dyn Device>>> {
        Self::scan_with(options, true)
    }

    /// The boards that run their firmware. An FX3's boot loader is left
    /// alone: nothing says that it is this board's.
    fn scan_unnamed(&self) -> Result<Vec<Box<dyn Device>>> {
        Self::scan_with(&[], false)
    }
}

/// Settings kept between acquisitions (`struct dev_context`).
#[derive(Clone, Debug)]
struct Settings {
    /// The rate the board has that is nearest to `wanted`.
    samplerate: u64,
    /// The rate that was asked for. The divider is always worked out from
    /// it: worked out from `samplerate`, a rate cut to whole hertz, it
    /// would be another one for the slow rates, and a slower one again at
    /// each capture (31 Hz asked for: 30, then 29, then 28).
    wanted: u64,
    limit_samples: u64,
    limit_msec: u64,
    capture_ratio: u64,
    threshold: [f64; protocol::NUM_PODS],
}

/// One board.
pub struct LogicBoole16Device {
    info: DeviceInfo,
    usb: UsbDeviceInfo,
    revision: &'static Revision,
    fw_version: u32,
    /// What the FPGA's design said of itself at the open.
    design: Design,
    channels: Vec<Channel>,
    groups: Vec<ChannelGroup>,
    settings: Settings,
    trigger: Option<Trigger>,
    firmware: FirmwareReader,
    /// The transport [`LogicBoole16Device::from_transport`] was given,
    /// until the open takes it. A scanned device has none.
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

impl LogicBoole16Device {
    /// A device on an open transport, probed as the scan probes one,
    /// nothing claimed; the open claims the interface on this transport.
    /// For a replayed recording, and the tests.
    pub fn from_transport(mut transport: Box<dyn Transport>) -> Result<Self> {
        let named = std::env::var(REVISION_ENV).ok();
        let mut dev = Self::probe(transport.as_mut(), read_firmware, named.as_deref())?;
        dev.pending = Some(transport);
        Ok(dev)
    }

    /// A device as the scan makes one (`usb_match_manuf_prod()` and
    /// `probe_device()`): the two strings that tell the board from other
    /// devices with its ids, its status, its revision (the one `named`,
    /// or the one its mark says) and its serial number, read through
    /// `transport`. Nothing is claimed, and nothing kept of the transport,
    /// which the caller drops.
    fn probe(
        transport: &mut dyn Transport,
        firmware: FirmwareReader,
        named: Option<&str>,
    ) -> Result<Self> {
        let usb = transport.info().clone();
        if usb.id() != ID {
            return Err(Error::arg("not a Logic Boole 16 that runs its firmware"));
        }
        let [manufacturer, product, serial] = transport.string_indexes()?;
        for (index, want) in [(manufacturer, protocol::MANUFACTURER), (product, protocol::PRODUCT)]
        {
            let got = crate::usb::read_string_ascii(transport, index)?;
            if got != want {
                return Err(Error::Arg(format!("'{got}' is not '{want}'")));
            }
        }
        // Its first request also keeps the firmware from giving up.
        let st = protocol::status(transport)?;
        if st.fw_version < protocol::FW_VERSION_MIN {
            log::error!(
                target: LOG_TARGET,
                "The board runs firmware version {}, and this driver needs version {} or later: unplug the board and plug it in again.",
                st.fw_version,
                protocol::FW_VERSION_MIN
            );
            return Err(Error::Firmware(format!(
                "the board runs firmware version {}",
                st.fw_version
            )));
        }
        let mut revision = None;
        if let Some(name) = named.filter(|n| !n.is_empty()) {
            revision = protocol::revision_by_name(name);
            if revision.is_none() {
                log::warn!(
                    target: LOG_TARGET,
                    "{REVISION_ENV} names no revision of the board that this driver knows."
                );
            }
        }
        if revision.is_none() {
            revision = protocol::mark(transport).ok().and_then(protocol::revision_by_mark);
        }
        let revision = revision.unwrap_or_else(|| {
            let r = protocol::revision_default();
            log::warn!(
                target: LOG_TARGET,
                "The board does not say which revision it is: taken for {}. Set {REVISION_ENV} if it is another.",
                r.name
            );
            r
        });
        let serial = if serial == 0 {
            String::new()
        } else {
            crate::usb::read_string_ascii(transport, serial).unwrap_or_default()
        };
        let channels = (0..protocol::NUM_CHANNELS)
            .map(|i| Channel::new(i, ChannelKind::Logic, format!("{}{}", POD_NAMES[i / 8], i % 8)))
            .collect();
        let groups = POD_NAMES
            .iter()
            .enumerate()
            .map(|(pod, name)| ChannelGroup::new(*name, (pod * 8..pod * 8 + 8).collect()))
            .collect();
        Ok(LogicBoole16Device {
            info: DeviceInfo {
                driver: DRIVER,
                vendor: "Near Field Supply".into(),
                model: "Logic Boole 16".into(),
                version: revision.name.into(),
                serial,
                conn: Some(usb.conn()),
            },
            usb,
            revision,
            fw_version: st.fw_version,
            design: Design { version: 0, num_stages: 0, fifo_words: 0, fastest: protocol::FASTEST },
            channels,
            groups,
            settings: Settings {
                samplerate: protocol::DEFAULT_SAMPLERATE,
                wanted: protocol::DEFAULT_SAMPLERATE,
                limit_samples: 0,
                limit_msec: 0,
                capture_ratio: 0,
                threshold: [protocol::DEFAULT_THRESHOLD; protocol::NUM_PODS],
            },
            trigger: None,
            firmware,
            pending: None,
            link: Arc::new(Mutex::new(None)),
            worker: None,
        })
    }

    /// The pod `group` names, `None` for the device.
    fn pod(group: Option<&str>) -> Result<Option<usize>> {
        let Some(name) = group else { return Ok(None) };
        match POD_NAMES.iter().position(|p| *p == name) {
            Some(pod) => Ok(Some(pod)),
            None => Err(Error::ChannelGroup(name.to_owned())),
        }
    }

    /// `lb16_init_device()`: after the board was opened, a capture that
    /// was left running stopped, the FPGA loaded unless it runs a design
    /// that will do, and the thresholds set.
    fn init(&mut self, link: &mut Link) -> Result<()> {
        let st = link.status()?;
        self.fw_version = st.fw_version;
        if st.streaming() {
            // This driver holds the interface, so that program has ended.
            log::info!(target: LOG_TARGET, "Stopping a capture that was left running.");
            link.stop_stream();
        }
        let running = if st.done_pin() { link.read_design().ok() } else { None };
        let regs = match running {
            Some(regs) if regs[protocol::REG_VERSION] >= protocol::DESIGN_VERSION_MIN => regs,
            _ => {
                let bits =
                    read_sized(self.firmware, protocol::BITSTREAM, protocol::BITSTREAM_SIZE_MAX)?;
                link.load_fpga(&bits)?;
                link.read_design()?
            }
        };
        self.design = Design::of(&regs);
        if self.design.version < protocol::DESIGN_VERSION_MIN {
            log::error!(
                target: LOG_TARGET,
                "The FPGA's design is version {}, and this driver needs version {} or later: install a newer {}.",
                self.design.version,
                protocol::DESIGN_VERSION_MIN,
                protocol::BITSTREAM
            );
            return Err(Error::Firmware(format!(
                "{} is design version {}",
                protocol::BITSTREAM,
                self.design.version
            )));
        }
        self.settings.samplerate =
            protocol::nearest_samplerate(self.design.fastest, self.settings.wanted).0;
        log::info!(
            target: LOG_TARGET,
            "Firmware version {}, design version {}, board {}.",
            self.fw_version,
            self.design.version,
            self.revision.name
        );
        link.set_thresholds(self.settings.threshold, self.revision)
    }

    /// `convert_trigger()`: each stage that has a match on an enabled
    /// channel as its mask, value, rise and fall, then the lengths, which
    /// are 0.
    fn stages(&self, trigger: Option<&Trigger>) -> Result<Vec<[u8; protocol::STAGE_SIZE]>> {
        let mut stages = Vec::new();
        for stage in trigger.iter().flat_map(|t| &t.stages) {
            let (mut mask, mut value, mut rise, mut fall) = (0u16, 0u16, 0u16, 0u16);
            let mut edges = 0;
            for c in &stage.conditions {
                if !self.channels.get(c.channel).is_some_and(|ch| ch.enabled) {
                    continue;
                }
                let bit = 1u16 << c.channel;
                match c.matches {
                    TriggerMatch::Zero => mask |= bit,
                    TriggerMatch::One => {
                        mask |= bit;
                        value |= bit;
                    }
                    TriggerMatch::Rising => {
                        rise |= bit;
                        edges += 1;
                    }
                    TriggerMatch::Falling => {
                        fall |= bit;
                        edges += 1;
                    }
                    TriggerMatch::Edge => {
                        rise |= bit;
                        fall |= bit;
                        edges += 1;
                    }
                    _ => return Err(not_applicable()),
                }
            }
            if mask == 0 && edges == 0 {
                continue;
            }
            // Of several edges in a stage, the FPGA waits for any one.
            if edges > 1 {
                let msg = "A trigger stage takes one edge, with levels on other channels.";
                log::error!(target: LOG_TARGET, "{msg}");
                return Err(Error::not_supported(msg));
            }
            // How many the design has is known once the board is open.
            if self.design.version != 0 && stages.len() >= self.design.num_stages {
                let msg = format!("The board has {} trigger stages.", self.design.num_stages);
                log::error!(target: LOG_TARGET, "{msg}");
                return Err(Error::not_supported(msg));
            }
            let mut bytes = [0u8; protocol::STAGE_SIZE];
            for (i, v) in [mask, value, rise, fall].into_iter().enumerate() {
                bytes[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
            }
            stages.push(bytes);
        }
        Ok(stages)
    }

    /// `lb16_acquisition_start()` up to RUN: a capture left running
    /// stopped, the registers written and read back, the stream started,
    /// the reads queued, and RUN raised.
    fn arm(&mut self, link: &mut Link) -> Result<Capture> {
        let st = link.status()?;
        if st.streaming() {
            link.stop_stream();
        }
        let Ok(regs) = link.read_design() else {
            let msg = "The FPGA does not answer: close the device and open it again.";
            log::error!(target: LOG_TARGET, "{msg}");
            return Err(Error::device(msg));
        };
        if regs[protocol::REG_STATUS] >> 5 != 0 {
            let msg = "The board is still busy with its last capture.";
            log::error!(target: LOG_TARGET, "{msg}");
            return Err(Error::device(msg));
        }
        let s = &self.settings;
        let stages = self.stages(self.trigger.as_ref())?;
        let plan = Plan::new(
            &self.design,
            s.wanted,
            s.limit_samples,
            s.limit_msec,
            s.capture_ratio,
            stages,
        )?;
        self.settings.samplerate = plan.rate;
        link.arm(&plan, self.design.version)?;
        let packet_size = match link.transport().max_packet_size(protocol::EP_IN) {
            Ok(size) if size > 0 => size,
            _ => 1024,
        };
        let queued = link.transport().bulk_in_stream(
            protocol::EP_IN,
            plan.transfer_size,
            protocol::NUM_TRANSFERS,
        );
        let stream = match queued {
            Ok(stream) => stream,
            Err(e) => {
                log::error!(
                    target: LOG_TARGET,
                    "Failed to submit a transfer: {}.",
                    libusb_error_name(&e)
                );
                // The stream was started for the reads.
                link.stop_stream();
                return Err(e);
            }
        };
        let cut = stream.cuts_at_timeouts();
        if let Err(e) = link.ctrl_out(protocol::REQ_RUN, 1, 0, &[]) {
            log::error!(target: LOG_TARGET, "The board did not start the capture.");
            // The reads that were queued are called off first.
            drop(stream);
            link.stop_stream();
            return Err(e);
        }
        log::debug!(
            target: LOG_TARGET,
            "Capture started: {} samples at {} Hz, {} trigger stages.",
            plan.samples,
            plan.rate,
            plan.stages.len()
        );
        Ok(Capture {
            decoder: Stream::new(&plan),
            transfer_size: plan.transfer_size,
            packet_size,
            stream: Some(stream),
            cut,
            state: State::Running,
            ended: false,
            maybe_ended: None,
            failure: None,
            listening: Arc::new(AtomicBool::new(true)),
            last_data: Instant::now(),
            last_poll: Instant::now(),
            ending: Instant::now(),
        })
    }
}

impl Device for LogicBoole16Device {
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
        Ok(match Self::pod(group)? {
            None => DEV_OPTIONS.to_vec(),
            Some(_) => POD_OPTIONS.to_vec(),
        })
    }

    fn get(&self, key: &Key, group: Option<&str>) -> Result<Value> {
        let pod = Self::pod(group)?;
        let s = &self.settings;
        Ok(match key {
            Key::Conn => Value::Str(self.usb.conn()),
            Key::Samplerate => Value::U64(s.samplerate),
            Key::LimitSamples => Value::U64(s.limit_samples),
            Key::LimitMsec => Value::U64(s.limit_msec),
            Key::CaptureRatio => Value::U64(s.capture_ratio),
            // For the device: pod A's, which is also pod B's unless the
            // pods were set apart.
            Key::VoltageThreshold => {
                let t = s.threshold[pod.unwrap_or(0)];
                Value::RangeF64(t, t)
            }
            other => return Err(Error::UnknownKey(other.id().to_owned())),
        })
    }

    fn set(&mut self, key: &Key, value: &Value, group: Option<&str>) -> Result<()> {
        let pod = Self::pod(group)?;
        let bad = || Error::Arg(format!("invalid value for {}", key.id()));
        match key {
            Key::Samplerate => {
                let rate = value.as_u64().ok_or_else(bad)?;
                if rate == 0 || rate > self.design.fastest {
                    return Err(Error::arg(format!(
                        "the samplerate is 1 Hz to {} Hz",
                        self.design.fastest
                    )));
                }
                self.settings.wanted = rate;
                self.settings.samplerate =
                    protocol::nearest_samplerate(self.design.fastest, rate).0;
            }
            Key::LimitSamples => self.settings.limit_samples = value.as_u64().ok_or_else(bad)?,
            Key::LimitMsec => self.settings.limit_msec = value.as_u64().ok_or_else(bad)?,
            Key::CaptureRatio => {
                let ratio = value.as_u64().ok_or_else(bad)?;
                if ratio > 100 {
                    return Err(bad());
                }
                self.settings.capture_ratio = ratio;
            }
            Key::VoltageThreshold => {
                // sigrok gives a threshold as the highest voltage that is
                // low and the lowest that is high. The board has one
                // voltage for both: with two numbers, midway between them.
                let Value::RangeF64(low, high) = *value else { return Err(bad()) };
                if high < low {
                    return Err(bad());
                }
                let volts = f64::midpoint(low, high);
                let r = self.revision;
                if !(r.thr_min..=r.thr_max).contains(&volts) {
                    let msg = format!(
                        "A threshold on this board ({}) is {} V to {} V.",
                        r.name, r.thr_min, r.thr_max
                    );
                    log::error!(target: LOG_TARGET, "{msg}");
                    return Err(Error::Arg(msg));
                }
                let mut slot = self.link.lock().expect("link lock");
                if slot.is_none() && self.worker.is_some() {
                    return Err(Error::Busy);
                }
                for (i, t) in self.settings.threshold.iter_mut().enumerate() {
                    if pod.is_none_or(|p| p == i) {
                        *t = volts;
                    }
                }
                if let Some(link) = slot.as_mut() {
                    return link.set_thresholds(self.settings.threshold, r);
                }
            }
            other => return Err(Error::UnknownKey(other.id().to_owned())),
        }
        Ok(())
    }

    fn list(&self, key: &Key, group: Option<&str>) -> Result<ValueList> {
        Self::pod(group)?;
        Ok(match key {
            Key::Samplerate => ValueList::U64(protocol::SAMPLERATES.to_vec()),
            // Those that this board's revision takes.
            Key::VoltageThreshold => ValueList::RangeF64(
                protocol::THRESHOLDS
                    .iter()
                    .take_while(|t| **t <= self.revision.thr_max)
                    .map(|t| (*t, *t))
                    .collect(),
            ),
            Key::TriggerMatch => ValueList::TriggerMatches(TRIGGER_MATCHES.to_vec()),
            other => return Err(Error::UnknownKey(other.id().to_owned())),
        })
    }

    /// `dev_open()`: the board found again at its port and its interface
    /// claimed (a program that uses the board holds its interface: the
    /// board's own software tells by that whether a capture is another
    /// program's), then [`LogicBoole16Device::init`].
    fn open(&mut self) -> Result<()> {
        if self.link.lock().expect("link lock").is_some() {
            return Ok(());
        }
        let mut t = match self.pending.take() {
            Some(t) => t,
            None => crate::usb::open(&self.usb).inspect_err(|_| {
                log::error!(target: LOG_TARGET, "Failed to open device on {}", self.usb.conn());
            })?,
        };
        t.claim_interface(protocol::INTERFACE).inspect_err(|e| match e {
            // Linux answers "busy" when another program has the
            // interface; macOS answers "access".
            Error::Busy => log::error!(target: LOG_TARGET, "Another program is using the board."),
            Error::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
                log::error!(target: LOG_TARGET, "Another program is using the board.");
            }
            e => log::error!(
                target: LOG_TARGET,
                "Unable to claim the interface: {}.",
                libusb_error_name(e)
            ),
        })?;
        let mut link = Link::new(t);
        if let Err(e) = self.init(&mut link) {
            log::error!(target: LOG_TARGET, "The board could not be made ready.");
            let _ = link.into_transport().release_interface(protocol::INTERFACE);
            return Err(e);
        }
        *self.link.lock().expect("link lock") = Some(link);
        Ok(())
    }

    fn close(&mut self) -> Result<()> {
        self.stop()?;
        self.pending = None;
        if let Some(link) = self.link.lock().expect("link lock").take() {
            let _ = link.into_transport().release_interface(protocol::INTERFACE);
        }
        Ok(())
    }

    fn trigger_features(&self) -> TriggerFeatures {
        TRIGGER_FEATURES
    }

    fn set_trigger(&mut self, trigger: Option<Trigger>) -> Result<()> {
        if let Some(t) = &trigger {
            t.check(&TRIGGER_FEATURES)?;
        }
        self.trigger = trigger;
        Ok(())
    }

    /// What a capture cannot start with, known before anything is sent.
    fn check_capture(&self, trigger: Option<&Trigger>) -> Result<()> {
        self.stages(trigger).map(|_| ())
    }

    fn start(&mut self, sink: PacketSink) -> Result<()> {
        if self.worker.is_some() {
            return Err(Error::Busy);
        }
        let Some(mut link) = self.link.lock().expect("link lock").take() else {
            return Err(Error::device("device is not open"));
        };
        let capture = match self.arm(&mut link) {
            Ok(c) => c,
            Err(e) => {
                *self.link.lock().expect("link lock") = Some(link);
                return Err(e);
            }
        };
        let slot = Arc::clone(&self.link);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = Arc::clone(&stop);
        // A stop or a close joins the thread, which must not wait on a
        // queue nobody reads.
        let sink = sink.stopped_by(&stop);
        let handle = std::thread::Builder::new()
            .name("logic-boole-16 acquisition".into())
            .spawn(move || {
                let outcome = capture.run(&mut link, &sink, &stop2);
                sink.end(outcome);
                *slot.lock().expect("link lock") = Some(link);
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

/// `enum lb16_state`, without the state in which the C driver waits for
/// its cancelled reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// RUN is high.
    Running,
    /// RUN is low; the last data and the empty packet.
    Ending,
}

/// One acquisition, from RUN high on.
struct Capture {
    decoder: Stream,
    transfer_size: usize,
    packet_size: usize,
    /// The reads kept waiting: the FPGA samples whether the host reads or
    /// not.
    stream: Option<Box<dyn BulkStream>>,
    /// The backend may cut a read at a timeout of its own
    /// ([`BulkStream::cuts_at_timeouts`]).
    cut: bool,
    state: State,
    /// The empty packet after the last data came.
    ended: bool,
    /// On a backend that cuts reads: when a read came that would be the
    /// end of the data were it not cut. It is, once nothing follows it.
    maybe_ended: Option<Instant>,
    /// A read failed, or the board left: nothing more is passed on.
    failure: Option<Error>,
    /// Somebody still takes the packets.
    listening: Arc<AtomicBool>,
    last_data: Instant,
    last_poll: Instant,
    ending: Instant,
}

impl Capture {
    /// `receive_transfer()` for a read that completed with `data`.
    fn received(&mut self, data: &[u8]) {
        if !data.is_empty() && self.failure.is_none() {
            self.last_data = Instant::now();
            self.decoder.bytes(data);
        }
        // The end of the data is an empty packet. It ends the read it
        // arrives in, which may hold the last data: so a read that is not
        // full and holds a whole number of packets. Where the backend
        // cuts a read at its own timeout such a read with data in it may
        // be a cut one, with more to come: it is the end only once
        // nothing has followed it (`reads`).
        if self.state == State::Ending
            && data.len() < self.transfer_size
            && data.len().is_multiple_of(self.packet_size)
        {
            if data.is_empty() || !self.cut {
                self.ended = true;
            } else {
                self.maybe_ended = Some(Instant::now());
            }
        } else if !data.is_empty() {
            self.maybe_ended = None;
        }
    }

    /// The reads that have come back, as the C driver's event loop takes
    /// them every 20 ms: at most one round of the ring at a time.
    fn reads(&mut self) {
        for i in 0..protocol::NUM_TRANSFERS {
            if self.ended {
                break;
            }
            let Some(stream) = self.stream.as_mut() else { break };
            let wait = if i == 0 { protocol::STATUS_POLL } else { Duration::ZERO };
            match stream.next(wait) {
                Ok(data) => self.received(&data),
                Err(Error::Timeout) => break,
                Err(e) => {
                    if self.failure.is_none() {
                        // libusb_error_name() of the transfer's status,
                        // which names those too.
                        let status = match &e {
                            Error::Disconnected => "LIBUSB_TRANSFER_NO_DEVICE",
                            Error::Device(m) if m.contains("stalled") => "LIBUSB_TRANSFER_STALL",
                            _ => "LIBUSB_TRANSFER_ERROR",
                        };
                        log::error!(
                            target: LOG_TARGET,
                            "Reading from the board failed: {status}."
                        );
                        self.failure = Some(e);
                    }
                    break;
                }
            }
        }
        if self.maybe_ended.is_some_and(|at| at.elapsed() >= protocol::END_SETTLE) {
            self.ended = true;
        }
        if self.ended
            && let Some(stream) = self.stream.as_mut()
        {
            // No read is queued again after the end.
            stream.set_depth(0);
        }
    }

    /// What the decoder makes goes to the session as it is made: a read
    /// of quiet inputs is far more samples than memory holds.
    fn forward(&mut self, sink: &PacketSink) {
        let (sink, listening) = (sink.clone(), Arc::clone(&self.listening));
        self.decoder.deliver_to(move |feed| {
            let packet = match feed {
                Feed::Samples(bytes) => Packet::logic(2, bytes),
                Feed::Trigger => Packet::Trigger,
            };
            if listening.load(Ordering::SeqCst) && !sink.send(packet) {
                listening.store(false, Ordering::SeqCst);
            }
        });
    }

    /// `begin_ending()`: RUN low, then the FX3's last buffer and an empty
    /// packet after it.
    fn begin_ending(&mut self, link: &mut Link) {
        self.state = State::Ending;
        self.ending = Instant::now();
        self.last_data = self.ending;
        let told = link
            .ctrl_out(protocol::REQ_RUN, 0, 0, &[])
            .and_then(|()| link.ctrl_out(protocol::REQ_STREAM_END, 0, 0, &[]));
        if let Err(e) = told {
            self.failure.get_or_insert(e);
        }
    }

    /// `poll_board()`: the firmware's status, and with a trigger where the
    /// trigger sample is.
    fn poll(&mut self, link: &mut Link) {
        let raw = match link.poll_status() {
            Ok(raw) => raw,
            Err(Error::Disconnected) => {
                log::error!(target: LOG_TARGET, "The board left USB during the capture.");
                self.failure.get_or_insert(Error::Disconnected);
                return;
            }
            Err(_) => return,
        };
        // Registers 18 to 37: the trigger's status is 34, its word 36.
        if self.decoder.waits_for_trigger()
            && let Ok(now) = link.reg_read(protocol::REG_SAMPLES, 0x20)
            && now[protocol::REG_TRIGGER - protocol::REG_SAMPLES] & protocol::TRG_SENT != 0
        {
            let at = protocol::REG_WORDS_BEFORE - protocol::REG_SAMPLES;
            self.decoder.trigger_known(u16::from_le_bytes([now[at], now[at + 1]]));
        }
        // Done: sampling has ended and every word has gone to the FX3.
        if raw[7] & protocol::FLAG_FPGA_ANSWERS != 0 && raw[63] & protocol::ST_DONE != 0 {
            self.begin_ending(link);
        }
    }

    /// `finish_acquisition()`: the stream stopped, and what arrived
    /// checked against the FPGA's counts, which stay until the next
    /// capture starts.
    fn finish(&mut self, link: &mut Link) {
        link.stop_stream();
        let after = link.status().and_then(|st| Ok((st, link.read_design()?)));
        if let Ok((st, regs)) = after {
            if regs[protocol::REG_TRIGGER] & protocol::TRG_SENT != 0 {
                let at = protocol::REG_WORDS_BEFORE;
                self.decoder.trigger_known(u16::from_le_bytes([regs[at], regs[at + 1]]));
            }
            let mut words = [0u8; 8];
            words[..6].copy_from_slice(&regs[protocol::REG_WORDS..protocol::REG_WORDS + 6]);
            let words = u64::from_le_bytes(words);
            if !self.ended && self.failure.is_none() {
                log::warn!(target: LOG_TARGET, "The end of the data did not arrive.");
            }
            if words != self.decoder.words_received {
                log::warn!(
                    target: LOG_TARGET,
                    "{} words arrived, the board sent {words}.",
                    self.decoder.words_received
                );
            }
            if st.pib_errors != 0 {
                log::warn!(
                    target: LOG_TARGET,
                    "The FX3 counted {} errors at its parallel port.",
                    st.pib_errors
                );
            }
            if regs[protocol::REG_FLAGS] & 1 != 0 {
                log::warn!(
                    target: LOG_TARGET,
                    "The FPGA threw away data that the FX3 did not take."
                );
            }
            if regs[protocol::REG_STATUS] & protocol::ST_OVERFLOW != 0 {
                log::warn!(
                    target: LOG_TARGET,
                    "The capture overflowed: the signals changed faster than the board passes on. It is shorter than asked for, and whole up to its last sample."
                );
            }
        } else {
            log::warn!(
                target: LOG_TARGET,
                "The board did not answer after the capture: what arrived could not be checked."
            );
        }
        self.decoder.finish();
        log::debug!(
            target: LOG_TARGET,
            "Capture ended: {} words, {} samples.",
            self.decoder.words_received,
            self.decoder.samples_sent
        );
    }

    /// `lb16_receive_data()`, round after round until the capture is
    /// over. The header goes first: data can come as soon as RUN is high.
    fn run(mut self, link: &mut Link, sink: &PacketSink, stop: &AtomicBool) -> Result<()> {
        self.listening.store(sink.send(Packet::header()), Ordering::SeqCst);
        self.forward(sink);
        loop {
            self.reads();
            let over = match self.state {
                State::Running => {
                    if self.failure.is_some() {
                        true
                    } else if stop.load(Ordering::SeqCst)
                        || !self.listening.load(Ordering::SeqCst)
                        || self.decoder.complete
                    {
                        self.begin_ending(link);
                        false
                    } else {
                        if self.last_poll.elapsed() >= protocol::STATUS_POLL {
                            self.last_poll = Instant::now();
                            self.poll(link);
                        }
                        false
                    }
                }
                // The reads are left to end by themselves while data may
                // come.
                State::Ending => {
                    self.ended
                        || self.failure.is_some()
                        || self.last_data.elapsed() > Duration::from_secs(1)
                        || self.ending.elapsed() > Duration::from_secs(5)
                }
            };
            if over {
                break;
            }
        }
        // The reads still queued are called off.
        self.stream = None;
        self.finish(link);
        self.failure.take().map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests;
