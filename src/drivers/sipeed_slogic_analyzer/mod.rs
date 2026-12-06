// Counterpart in sigrok:
//   libsigrok/src/hardware/sipeed-slogic-analyzer/api.c,
//   libsigrok/src/hardware/sipeed-slogic-analyzer/protocol.c (the acquisition),
//   libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic_usb.c (the open and the capture),
//   Copyright (C) 2023-2025 Shenzhen Sipeed Technology Co., Ltd.,
//   with commits by taorye
//   (libsigrok 61cf6c96).
// This file is a port of the sigrok counterpart, GPL-3.0-or-later like it.

//! sipeed-slogic-analyzer: the Sipeed `SLogic16` U3 (16 channels, 200 MHz,
//! 800 MHz with four) and `SLogic32` U3 (32 channels, 200 MHz, 1400 MHz
//! with four), USB 3 logic analyzers with an adjustable input threshold
//! that stream every sample to the host.
//!
//! The driver is not in sigrok. Its counterpart is the vendor's, proposed
//! to sigrok in pull request 275, which oxrok's oracle carries
//! (`oxrok/libsigrok`, `src/hardware/sipeed-slogic-analyzer`); the
//! protocol is summarised in [`protocol`]. The firmware comes with the
//! analyzer and nothing is uploaded.
//!
//! The scan, the open and a capture send what the C driver sends, in its
//! order. Where this driver differs from it:
//!
//! - The `SLogic8` U2 and the Combo 8 (`359f:3000`, `359f:0300`), which
//!   the C driver runs with another protocol, are not claimed.
//! - A samplerate the mode and the link do not have, a channel count
//!   that is no mode and a pattern of no name are refused. The C driver
//!   warns and takes the highest rate, all the channels, or says nothing
//!   and takes the inputs.
//! - A threshold outside 0 to 6 V is refused. The C driver takes it and
//!   sends the nearer end.
//! - A level trigger that holds on the first sample after those kept from
//!   before it fires there. In C it may wait until one of its channels
//!   changes ([`protocol::Acc`]).
//! - A capture whose samples stop, or never start after a second run, or
//!   whose transfer fails, is a failed capture. The C driver logs the
//!   error and ends it as any other.
//! - A run is given half a second to bring its first samples before the
//!   analyzer is started again, where the C driver gives it 50 to 110 ms.
//! - On Linux at most 8 MiB of transfers are in flight, where the C
//!   driver asks for up to 32 and takes what the system gives.
//! - `transfer_size` sets the size of the sample transfers, which the C
//!   driver always picks itself (about 5 ms of samples, 2 MiB at most): on
//!   one Mac, at the analyzer's full 400 MB/s, samples were lost where a
//!   transfer ended, and far fewer with transfers of 64 MiB.
//! - `continuous` can be set, where in C it only says that a capture
//!   needs no limit: set, the capture runs until it is stopped and the
//!   sample limit waits; a sample limit set after it ends that. It reads
//!   true also with no sample limit, which is a capture without end too.
//! - The transfers that wait to be made into packets are held to 512 MiB,
//!   and a capture that passes it fails: the samples come faster than
//!   their consumer takes them. The C core's queue has no bound.

#![forbid(unsafe_code)]

pub mod protocol;

use crate::core::key::CustomKey;
use crate::core::option::min_max_step_thresholds;
use crate::core::{
    Access, Channel, ChannelGroup, Device, DeviceClass, DeviceInfo, Driver, Error, Key, OptionDesc,
    Packet, PacketSink, Result, Trigger, TriggerMatch, Value, ValueKind, ValueList,
};
use crate::usb::{BulkStream, Speed, Transport, UsbDeviceInfo, UsbId, split_conn};
use protocol::{Acc, Config, End, Link, Model, Out, RateFit, Report, TriggerSpec};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The target of this driver's log records.
const LOG_TARGET: &str = DRIVER;

const DRIVER: &str = "sipeed-slogic-analyzer";
/// The threshold of a device just found or opened: the seventeenth step
/// of 0.1 V as the list of thresholds adds them up, so that `--show`
/// marks it.
const DEFAULT_THRESHOLD: f64 = 1.700_000_000_000_000_4;
/// How long the capture's thread waits for a transfer before it looks at
/// its stop flag and at the clock.
const POLL: Duration = Duration::from_millis(20);

static KEY_TRANSFER_SIZE: CustomKey = CustomKey {
    id: "transfer_size",
    name: "Transfer size",
    description: "Bytes of each USB transfer of samples, rounded up to 32 KiB; 0 for about 5 ms of samples, 2 MiB at most.",
    kind: ValueKind::U64,
};
const TRANSFER_SIZE: Key = Key::Custom(&KEY_TRANSFER_SIZE);

/// The driver.
pub struct SlogicDriver;

static CLASSES: [DeviceClass; 1] = [DeviceClass::LogicAnalyzer];
static SCAN_OPTIONS: [Key; 1] = [Key::Conn];
/// `devopts[]`, in its order, then what the C driver has not.
static DEV_OPTIONS: [OptionDesc; 9] = [
    OptionDesc::new(Key::Continuous, Access::GET_SET),
    OptionDesc::new(Key::LimitSamples, Access::GET_SET),
    OptionDesc::new(Key::PatternMode, Access::GET_SET_LIST),
    OptionDesc::new(Key::Samplerate, Access::GET_SET_LIST),
    OptionDesc::new(Key::TriggerMatch, Access::LIST),
    OptionDesc::new(Key::CaptureRatio, Access::GET_SET),
    OptionDesc::new(Key::VoltageThreshold, Access::GET_SET_LIST),
    OptionDesc::new(Key::NumLogicChannels, Access::GET_SET),
    OptionDesc::new(TRANSFER_SIZE, Access::GET_SET),
];
static TRIGGER_MATCHES: [TriggerMatch; 5] = [
    TriggerMatch::Zero,
    TriggerMatch::One,
    TriggerMatch::Rising,
    TriggerMatch::Falling,
    TriggerMatch::Edge,
];

impl Driver for SlogicDriver {
    fn id(&self) -> &'static str {
        DRIVER
    }

    fn long_name(&self) -> &'static str {
        "Sipeed SLogic Analyzer"
    }

    fn scan_options(&self) -> &'static [Key] {
        &SCAN_OPTIONS
    }

    fn classes(&self) -> &'static [DeviceClass] {
        &CLASSES
    }

    fn usb_claims(&self) -> Vec<crate::core::UsbClaim> {
        protocol::MODELS
            .iter()
            .map(|m| {
                crate::core::UsbClaim::ids(protocol::VENDOR_ID, m.product_id, "Sipeed", m.product)
            })
            .collect()
    }

    /// `scan()`: every analyzer, or with `conn=` (`VID.PID` or
    /// `BUS.ADDRESS`) those it names. Each is opened for its serial
    /// number and its link's speed, with no interface claimed, and closed
    /// again: the open opens it anew, so a rescan while a scanned device
    /// is kept is not refused the device.
    fn scan(&self, options: &[(Key, Value)]) -> Result<Vec<Box<dyn Device>>> {
        let mut conn = None;
        for (key, value) in options {
            match key {
                Key::Conn => conn = value.as_str().map(str::to_owned),
                other => return Err(Error::UnknownKey(other.id().to_owned())),
            }
        }
        let mut devices: Vec<Box<dyn Device>> = Vec::new();
        let wanted = match &conn {
            None => None,
            Some(c) => {
                // As `sr_usb_find()`: any USB device may be the one named.
                let spec = split_conn(c).ok();
                let named = spec.is_some_and(|s| {
                    crate::usb::list_devices().is_ok_and(|all| all.iter().any(|d| s.matches(d)))
                });
                if !named {
                    log::error!(target: LOG_TARGET, "No USB device matches conn={c}.");
                    return Ok(devices);
                }
                spec
            }
        };
        for model in protocol::MODELS {
            let id = UsbId { vendor: protocol::VENDOR_ID, product: model.product_id };
            for info in crate::usb::find_devices(&[id])? {
                if wanted.is_some_and(|w| !w.matches(&info)) {
                    continue;
                }
                let found = crate::usb::open(&info).and_then(|mut t| {
                    let mut dev = SlogicDevice::probe(t.as_mut())?;
                    // The listed device, which the open can open again (a
                    // replay's transport knows no handle).
                    dev.usb = info.clone();
                    Ok(dev)
                });
                match found {
                    Ok(dev) => devices.push(Box::new(dev)),
                    Err(e) => {
                        log::debug!(
                            target: LOG_TARGET,
                            "{} at USB {}: {e}",
                            model.name,
                            info.conn()
                        );
                        // Otherwise the user only sees that nothing was found.
                        log::warn!(
                            target: LOG_TARGET,
                            "{} at USB {}.{} cannot be opened: it is in use by another program \
                             (close other SLogic or test tools) or not accessible (Linux: udev \
                             rule).",
                            model.name,
                            info.bus,
                            info.address
                        );
                    }
                }
            }
        }
        Ok(devices)
    }
}

/// The serial number as the C scan reads it: the string descriptor, read
/// through the open device. A device without one has none.
fn read_serial(t: &mut dyn Transport) -> String {
    let index = t.string_indexes().map_or(0, |[_, _, serial]| serial);
    crate::usb::read_string_ascii(t, index).unwrap_or_default()
}

/// Settings kept between acquisitions (`struct dev_context`).
#[derive(Clone, Debug)]
struct Settings {
    limit_samples: u64,
    /// The capture runs until it is stopped, whatever the limit.
    continuous: bool,
    samplerate: u64,
    /// The mode: how many channels are sampled.
    channels: u32,
    /// An index of [`protocol::PATTERNS`].
    pattern: u32,
    /// Percent of the limit kept from before the trigger.
    capture_ratio: u64,
    threshold: (f64, f64),
    /// Bytes of a sample transfer; 0 for the C driver's choice.
    transfer_size: u64,
}

impl Settings {
    /// The samples a capture ends at, 0 for one that runs until stopped.
    fn limit(&self) -> u64 {
        if self.continuous { 0 } else { self.limit_samples }
    }
}

/// One analyzer.
pub struct SlogicDevice {
    info: DeviceInfo,
    usb: UsbDeviceInfo,
    model: &'static Model,
    speed: Option<Speed>,
    channels: Vec<Channel>,
    groups: Vec<ChannelGroup>,
    settings: Settings,
    trigger: Option<Trigger>,
    /// The transport [`SlogicDevice::from_transport`] was given, until
    /// the open takes it. A scanned device has none: its open opens the
    /// analyzer again.
    pending: Option<Box<dyn Transport>>,
    /// The open link; an acquisition holds it while it runs.
    link: Arc<Mutex<Option<Link>>>,
    worker: Option<Worker>,
}

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

impl SlogicDevice {
    /// A device on an open transport: the serial number read, the link's
    /// speed taken from the host, nothing claimed; the open takes the
    /// transport. For a replayed recording, and the tests.
    pub fn from_transport(mut transport: Box<dyn Transport>) -> Result<Self> {
        let mut dev = Self::probe(transport.as_mut())?;
        dev.pending = Some(transport);
        Ok(dev)
    }

    /// A device as the scan makes one: the serial number read through
    /// `transport` and the link's speed taken from the host, nothing
    /// claimed, and nothing kept of the transport, which the caller drops.
    fn probe(transport: &mut dyn Transport) -> Result<Self> {
        let usb = transport.info().clone();
        let model = Some(usb.vendor_id)
            .filter(|v| *v == protocol::VENDOR_ID)
            .and_then(|_| Model::of_product(usb.product_id))
            .ok_or_else(|| Error::arg("not an SLogic16 U3 or SLogic32 U3"))?;
        let serial = read_serial(transport);
        let speed = transport.link_speed();
        let all = model.channels();
        let mut dev = SlogicDevice {
            info: DeviceInfo {
                driver: DRIVER,
                vendor: String::new(),
                model: model.product.to_owned(),
                version: String::new(),
                serial,
                // The C driver has no `conn` to read, so a scan shows none.
                conn: None,
            },
            usb,
            model,
            speed,
            channels: (0..all as usize).map(Channel::logic).collect(),
            groups: vec![ChannelGroup::new("LA", (0..all as usize).collect())],
            settings: Settings {
                limit_samples: 0,
                continuous: false,
                samplerate: u64::MAX,
                channels: all,
                pattern: 0,
                capture_ratio: 10,
                threshold: (DEFAULT_THRESHOLD, DEFAULT_THRESHOLD),
                transfer_size: 0,
            },
            trigger: None,
            pending: None,
            link: Arc::new(Mutex::new(None)),
            worker: None,
        };
        dev.apply_link_name();
        dev.apply_channel_mode(all);
        Ok(dev)
    }

    /// `apply_link_name()`: the link goes first in the name, `(5G)
    /// SLogic16 U3`, as the vendor's programs show it.
    fn apply_link_name(&mut self) {
        self.info.vendor =
            protocol::link_tag(self.speed).map(|t| format!("({t})")).unwrap_or_default();
    }

    /// `apply_channel_mode()`: the mode, and the rate held to what it and
    /// the link allow.
    fn apply_channel_mode(&mut self, channels: u32) {
        self.settings.channels = channels;
        let limit = self.limit_samplerate();
        self.settings.samplerate = self.settings.samplerate.min(limit);
    }

    /// The highest rate of the mode on the link.
    fn limit_samplerate(&self) -> u64 {
        protocol::link_max_rate(self.model, self.settings.channels, self.speed)
    }

    fn rates(&self) -> Vec<u64> {
        protocol::rate_list(self.model, self.settings.channels, self.speed)
    }

    /// The transport of a device opened again: the one the scan found,
    /// or, as it may have come back at another address, the analyzer on
    /// the same port, or else the one with the same serial number
    /// (`slogic_find()`).
    fn reopen(&self) -> Result<Box<dyn Transport>> {
        let first = match crate::usb::open(&self.usb) {
            Ok(t) => return Ok(t),
            Err(e) => e,
        };
        let id = UsbId { vendor: protocol::VENDOR_ID, product: self.model.product_id };
        let found = crate::usb::find_devices(&[id]).unwrap_or_default();
        let by_port = found
            .iter()
            .find(|d| !d.ports.is_empty() && d.bus == self.usb.bus && d.ports == self.usb.ports);
        if let Some(t) = by_port.and_then(|d| crate::usb::open(d).ok()) {
            return Ok(t);
        }
        for d in &found {
            if let Ok(mut t) = crate::usb::open(d)
                && !self.info.serial.is_empty()
                && read_serial(t.as_mut()) == self.info.serial
            {
                return Ok(t);
            }
        }
        log::error!(target: LOG_TARGET, "Device not found (unplugged?).");
        Err(first)
    }

    /// `map_trigger()`: the session's trigger as the analyzer's single
    /// stage. Matches on disabled channels are left out, as in C.
    fn trigger_spec(&self, trigger: Option<&Trigger>) -> Result<Option<TriggerSpec>> {
        let Some(t) = trigger.filter(|t| !t.stages.is_empty()) else { return Ok(None) };
        if t.stages.len() > 1 {
            log::error!(target: LOG_TARGET, "SLogic supports a single trigger stage.");
            return Err(Error::not_supported("a trigger of more than one stage"));
        }
        let mut spec = TriggerSpec::default();
        for c in &t.stages[0].conditions {
            let Some(ch) = self.channels.iter().find(|ch| ch.index == c.channel && ch.enabled)
            else {
                continue;
            };
            if c.channel >= self.settings.channels as usize {
                log::error!(
                    target: LOG_TARGET,
                    "Trigger on {}, outside the {}-channel mode.",
                    ch.name,
                    self.settings.channels
                );
                return Err(Error::Arg(format!(
                    "trigger on {}, outside the {}-channel mode",
                    ch.name, self.settings.channels
                )));
            }
            if !spec.add(c.channel, c.matches) {
                return Err(Error::not_supported("this trigger match"));
            }
        }
        Ok(Some(spec).filter(|s| !s.is_empty()))
    }

    /// `sipeed_slogic_acquisition_start()` up to the run: the capture as
    /// the analyzer will be told, and what the host makes of its stream.
    fn capture(&self) -> Result<(Capture, Acc)> {
        let s = &self.settings;
        let spec = self.trigger_spec(self.trigger.as_ref())?;
        let config = Config {
            channels: s.channels,
            samplerate: s.samplerate,
            threshold: f64::midpoint(s.threshold.0, s.threshold.1),
            pattern: s.pattern,
        };
        let limit = s.limit();
        log::info!(
            target: LOG_TARGET,
            "Need {}x {}ch@{}MHz.",
            limit,
            s.channels,
            s.samplerate / 1_000_000
        );
        if self.model.max_rate(s.channels) == 0 || s.samplerate == 0 {
            log::error!(target: LOG_TARGET, "Failed to start the capture (-2).");
            return Err(Error::arg("the analyzer has no such mode"));
        }
        let pretrigger = if spec.is_some() && limit != 0 {
            (u128::from(limit) * u128::from(s.capture_ratio) / 100) as u64
        } else {
            0
        };
        let acc = Acc::new(s.channels, limit, spec, pretrigger, self.model.first_drop);
        let rate_bytes = s.samplerate * u64::from(s.channels) / 8;
        // Without a trigger a capture with a limit asks for its bytes and
        // no more.
        let need_raw = if limit != 0 && !acc.has_trigger() {
            protocol::bytes_for_samples(s.channels, limit)
                .saturating_add(self.model.first_drop as u64)
        } else {
            0
        };
        let size = protocol::fixed_size(s.transfer_size, need_raw)
            .unwrap_or_else(|| protocol::pick_size(rate_bytes, need_raw));
        let capture = Capture {
            model: self.model,
            config,
            limit,
            triggered: acc.has_trigger(),
            need_raw,
            size,
            duration_ms: protocol::duration_ms(size, rate_bytes),
            ring: protocol::ring(need_raw, size, protocol::IN_FLIGHT_BYTES),
            rearms: 0,
        };
        Ok((capture, acc))
    }
}

impl Device for SlogicDevice {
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

    /// `config_channel_set()`: a channel enabled or disabled picks the
    /// narrowest mode that still has the highest enabled channel, both
    /// ways. With none enabled the mode stays.
    fn enable_channel(&mut self, pos: usize, enabled: bool) -> Result<()> {
        let c = self.channels.get_mut(pos).ok_or_else(|| Error::arg("no such channel"))?;
        if c.enabled == enabled {
            return Ok(());
        }
        c.enabled = enabled;
        let want = self.channels.iter().filter(|c| c.enabled).map(|c| c.index + 1).max();
        let mode = want.and_then(|w| self.model.mode_for(u32::try_from(w).unwrap_or(u32::MAX)));
        if let Some(mode) = mode
            && mode != self.settings.channels
        {
            self.apply_channel_mode(mode);
        }
        Ok(())
    }

    fn rename_channel(&mut self, pos: usize, name: &str) -> Result<()> {
        let c = self.channels.get_mut(pos).ok_or_else(|| Error::arg("no such channel"))?;
        name.clone_into(&mut c.name);
        Ok(())
    }

    fn options(&self, group: Option<&str>) -> Result<Vec<OptionDesc>> {
        match group {
            None => Ok(DEV_OPTIONS.to_vec()),
            // As in C, where the list of a group fails.
            Some(g) if self.groups.iter().any(|x| x.name.eq_ignore_ascii_case(g)) => {
                Err(Error::not_supported("options of a channel group"))
            }
            Some(g) => Err(Error::ChannelGroup(g.to_owned())),
        }
    }

    /// `config_get()`. Nothing of a group is read or set: libsigrok asks
    /// for the group's options first, which fail.
    fn get(&self, key: &Key, group: Option<&str>) -> Result<Value> {
        if group.is_some() {
            return Err(Error::not_supported("options of a channel group"));
        }
        let s = &self.settings;
        Ok(match key {
            Key::Samplerate => Value::U64(s.samplerate),
            Key::NumLogicChannels => Value::I32(s.channels as i32),
            Key::PatternMode => Value::Str(protocol::PATTERNS[s.pattern as usize].to_owned()),
            Key::LimitSamples => Value::U64(s.limit_samples),
            Key::Continuous => Value::Bool(s.limit() == 0),
            Key::CaptureRatio => Value::U64(s.capture_ratio),
            Key::VoltageThreshold => Value::RangeF64(s.threshold.0, s.threshold.1),
            k if *k == TRANSFER_SIZE => Value::U64(s.transfer_size),
            other => return Err(Error::UnknownKey(other.id().to_owned())),
        })
    }

    /// `config_set()`, with the refusals the module documentation lists.
    fn set(&mut self, key: &Key, value: &Value, group: Option<&str>) -> Result<()> {
        if group.is_some() {
            return Err(Error::not_supported("options of a channel group"));
        }
        let bad = || Error::Arg(format!("invalid value for {}", key.id()));
        match key {
            Key::Samplerate => {
                let rate = value.as_u64().ok_or_else(bad)?;
                if !self.rates().contains(&rate) {
                    return Err(Error::Arg(format!(
                        "no samplerate {rate} with {} channels on this link, {} MHz at most",
                        self.settings.channels,
                        self.limit_samplerate() / 1_000_000
                    )));
                }
                self.settings.samplerate = rate;
            }
            Key::NumLogicChannels => {
                let Value::I32(n) = *value else { return Err(bad()) };
                let mode = u32::try_from(n)
                    .ok()
                    .filter(|n| self.model.max_rate(*n) != 0)
                    .ok_or_else(|| {
                        let modes: Vec<String> =
                            self.model.modes.iter().map(|(n, _)| n.to_string()).collect();
                        Error::Arg(format!("logic_channels is one of {}", modes.join(", ")))
                    })?;
                self.apply_channel_mode(mode);
                // Exactly the mode's channels are enabled.
                for c in &mut self.channels {
                    c.enabled = c.index < mode as usize;
                }
            }
            Key::PatternMode => {
                let name = value.as_str().ok_or_else(bad)?;
                let mode = protocol::PATTERNS.iter().position(|p| *p == name).ok_or_else(bad)?;
                self.settings.pattern = mode as u32;
            }
            Key::LimitSamples => {
                self.settings.limit_samples = value.as_u64().ok_or_else(bad)?;
                // The limit asked for last is the one that holds.
                self.settings.continuous = false;
            }
            Key::Continuous => self.settings.continuous = value.as_bool().ok_or_else(bad)?,
            Key::CaptureRatio => {
                let ratio = value.as_u64().ok_or_else(bad)?;
                if ratio > 100 {
                    return Err(Error::arg("capture ratio must be 0..100"));
                }
                self.settings.capture_ratio = ratio;
            }
            Key::VoltageThreshold => {
                let Value::RangeF64(low, high) = *value else { return Err(bad()) };
                if !(0.0..=6.0).contains(&low) || !(0.0..=6.0).contains(&high) {
                    return Err(Error::arg("voltage_threshold is 0 to 6 V"));
                }
                self.settings.threshold = (low, high);
            }
            k if *k == TRANSFER_SIZE => {
                let size = value.as_u64().ok_or_else(bad)?;
                if size > protocol::MAX_TRANSFER_SIZE {
                    return Err(Error::Arg(format!(
                        "transfer_size is at most {} MiB",
                        protocol::MAX_TRANSFER_SIZE >> 20
                    )));
                }
                self.settings.transfer_size = size;
            }
            other => return Err(Error::UnknownKey(other.id().to_owned())),
        }
        Ok(())
    }

    fn list(&self, key: &Key, _group: Option<&str>) -> Result<ValueList> {
        Ok(match key {
            Key::Samplerate => ValueList::U64(self.rates()),
            Key::TriggerMatch => ValueList::TriggerMatches(TRIGGER_MATCHES.to_vec()),
            Key::PatternMode => {
                ValueList::Str(protocol::PATTERNS.iter().map(|p| (*p).to_owned()).collect())
            }
            Key::VoltageThreshold => ValueList::RangeF64(min_max_step_thresholds(0.0, 6.0, 0.1)),
            other => return Err(Error::UnknownKey(other.id().to_owned())),
        })
    }

    /// `dev_open()` and `slogic_dev_open()`: the interface claimed, then
    /// the analyzer brought to rest whatever a killed capture left it
    /// doing: a stop, the endpoint's halt cleared and its old samples
    /// read away, a reset.
    fn open(&mut self) -> Result<()> {
        if self.link.lock().expect("link lock").is_some() {
            return Ok(());
        }
        let mut t = match self.pending.take() {
            Some(t) => t,
            None => self.reopen()?,
        };
        t.claim_interface(protocol::INTERFACE).inspect_err(|e| match e {
            Error::Busy => log::error!(
                target: LOG_TARGET,
                "Unable to claim USB interface. Another program or driver has already claimed it."
            ),
            e => {
                log::error!(
                    target: LOG_TARGET,
                    "Unable to claim USB interface: {}.",
                    crate::usb::libusb_error_name(e)
                );
            }
        })?;
        let mut link = Link::new(t, self.model);
        let _ = link.stop(2);
        link.clear_halt();
        link.drain();
        let _ = link.reset();
        // The link may differ from the scan's after a replug.
        self.speed = link.transport().link_speed();
        log::info!(
            target: LOG_TARGET,
            "opened {} on {} link",
            self.model.name,
            protocol::link_name(self.speed)
        );
        // The C driver does not look. On a 16U3 with firmware of 2025-12 it
        // and this driver both saw one capture in nine run at the rate or
        // the channel mode of the capture before, and samples lost from
        // 160 MHz with 16 channels on; an update ended both
        // (docs/DEVICES.md).
        if let Some(advice) = self.model.firmware_advice(&self.info.serial) {
            log::warn!(target: LOG_TARGET, "{advice}");
        }
        self.apply_channel_mode(self.settings.channels);
        self.apply_link_name();
        self.settings.threshold = (DEFAULT_THRESHOLD, DEFAULT_THRESHOLD);
        *self.link.lock().expect("link lock") = Some(link);
        Ok(())
    }

    fn close(&mut self) -> Result<()> {
        self.stop()?;
        self.pending = None;
        drop(self.link.lock().expect("link lock").take());
        Ok(())
    }

    fn set_trigger(&mut self, trigger: Option<Trigger>) -> Result<()> {
        if let Some(t) = &trigger {
            t.check(&self.trigger_features())?;
        }
        self.trigger = trigger;
        Ok(())
    }

    fn check_capture(&self, trigger: Option<&Trigger>) -> Result<()> {
        self.trigger_spec(trigger).map(|_| ())
    }

    fn start(&mut self, sink: PacketSink) -> Result<()> {
        if self.worker.is_some() {
            return Err(Error::Busy);
        }
        let (capture, acc) = self.capture()?;
        let Some(mut link) = self.link.lock().expect("link lock").take() else {
            return Err(Error::device("device is not open"));
        };
        match capture.begin(&mut link) {
            Ok(stream) => {
                let slot = Arc::clone(&self.link);
                let stop = Arc::new(AtomicBool::new(false));
                let stop2 = Arc::clone(&stop);
                // A stop or a close joins the thread, which must not wait on
                // a queue nobody reads.
                let sink = sink.stopped_by(&stop);
                let handle = std::thread::Builder::new()
                    .name("sipeed-slogic acquisition".into())
                    .spawn(move || {
                        let outcome = capture.run(acc, stream, &mut link, &sink, &stop2);
                        sink.end(outcome);
                        *slot.lock().expect("link lock") = Some(link);
                    })
                    .map_err(Error::Io)?;
                self.worker = Some(Worker { stop, handle });
                Ok(())
            }
            Err(e) => {
                *self.link.lock().expect("link lock") = Some(link);
                Err(e)
            }
        }
    }

    fn stop(&mut self) -> Result<()> {
        if let Some(w) = self.worker.take() {
            w.stop.store(true, Ordering::SeqCst);
            let _ = w.handle.join();
        }
        Ok(())
    }
}

/// One acquisition (`slogic_capture`): `slogic_capture_start()` in
/// [`Capture::begin`], the transfer callback and `slogic_capture_poll()`
/// in [`Capture::run`].
struct Capture {
    model: &'static Model,
    config: Config,
    limit: u64,
    /// The capture waits for a trigger.
    triggered: bool,
    /// Wire bytes a capture with a limit and no trigger takes; else 0.
    need_raw: u64,
    size: usize,
    duration_ms: u64,
    ring: usize,
    rearms: u32,
}

/// Why a capture's thread left its loop.
enum Left {
    /// The limit is met.
    Done,
    /// Every transfer asked for came back.
    RingDone,
    /// The stop flag, or nobody takes the packets any more.
    Stopped,
    /// The analyzer is gone.
    Gone,
    /// It failed.
    Failed(&'static str, Error),
}

/// The transfers taken from the analyzer and not yet made into packets
/// (the C core's queue between its transfer callback and its consumer).
/// The analyzer cannot wait: what is not read from it is lost with no
/// word, so the thread that takes its transfers must never be held up by
/// whoever takes the samples, a slow output for one.
#[derive(Default)]
struct Backlog {
    state: Mutex<BacklogState>,
    ready: std::sync::Condvar,
}

#[derive(Default)]
struct BacklogState {
    transfers: std::collections::VecDeque<Vec<u8>>,
    bytes: usize,
    peak: usize,
    closed: bool,
}

impl Backlog {
    /// Adds a transfer. The bytes then waiting.
    fn push(&self, data: Vec<u8>) -> usize {
        let mut s = self.state.lock().expect("backlog lock");
        s.bytes += data.len();
        s.peak = s.peak.max(s.bytes);
        s.transfers.push_back(data);
        self.ready.notify_one();
        s.bytes
    }

    /// The next transfer, waited for; `None` once the backlog is closed
    /// and empty.
    fn pop(&self) -> Option<Vec<u8>> {
        let mut s = self.state.lock().expect("backlog lock");
        loop {
            if let Some(data) = s.transfers.pop_front() {
                s.bytes -= data.len();
                return Some(data);
            }
            if s.closed {
                return None;
            }
            s = self.ready.wait(s).expect("backlog lock");
        }
    }

    /// No transfer follows.
    fn close(&self) {
        self.state.lock().expect("backlog lock").closed = true;
        self.ready.notify_all();
    }

    /// The most bytes that ever waited.
    fn peak(&self) -> usize {
        self.state.lock().expect("backlog lock").peak
    }
}

/// What the two threads of a capture tell each other.
#[derive(Default)]
struct Signals {
    /// The limit is met.
    done: AtomicBool,
    /// Nobody takes the packets any more.
    deaf: AtomicBool,
    /// The capture was stopped: what still waits is delivered only if no
    /// trigger is waited for, as in C.
    stopped: AtomicBool,
}

impl Capture {
    /// The transfers of one run, queued before it starts.
    fn submit(&self, link: &mut Link) -> Result<Box<dyn BulkStream>> {
        link.transport().bulk_in_stream(self.model.ep_in, self.size, self.ring)
    }

    /// A stop, then the reset, the settings, the transfers and the run.
    fn begin(&self, link: &mut Link) -> Result<Box<dyn BulkStream>> {
        let _ = link.stop(2);
        if let Err(e) = link.prepare(&self.config) {
            log::error!(target: LOG_TARGET, "configure failed ({})", e.code());
            log::error!(
                target: LOG_TARGET,
                "Failed to start the capture ({}).",
                if e.code() == -2 { -2 } else { -3 }
            );
            return Err(e.into());
        }
        let stream = self.submit(link).inspect_err(|e| {
            log::debug!(target: LOG_TARGET, "The sample transfers: {e}");
            log::error!(target: LOG_TARGET, "cannot submit any USB transfer");
            log::error!(target: LOG_TARGET, "Failed to start the capture (-3).");
        })?;
        if let Err(e) = link.run() {
            log::error!(target: LOG_TARGET, "RUN failed ({})", e.code());
            drop(stream);
            let _ = link.stop(protocol::STOP_TRIES);
            log::error!(target: LOG_TARGET, "Failed to start the capture (-3).");
            return Err(e.into());
        }
        log::debug!(
            target: LOG_TARGET,
            "capture: {}ch@{}MHz limit={} xfer={}x{} ({}ms){}",
            self.config.channels,
            self.config.samplerate as f64 / 1e6,
            self.limit,
            self.size,
            self.ring,
            self.duration_ms,
            if self.triggered { " triggered" } else { "" }
        );
        Ok(stream)
    }

    /// `rearm()`: a run that brought nothing is started over, once. No
    /// sample was taken yet, so the accounting has nothing to forget.
    fn rearm(&mut self, link: &mut Link) -> Result<Box<dyn BulkStream>> {
        let _ = link.stop(2);
        link.prepare(&self.config).map_err(Error::from)?;
        let stream = self.submit(link)?;
        link.run().map_err(Error::from)?;
        self.rearms += 1;
        log::info!(target: LOG_TARGET, "acquisition stall recovery: restarted capture.");
        Ok(stream)
    }

    /// The capture, on two threads as in C: this one takes the transfers
    /// as they complete and does nothing that could hold it up, a second
    /// one makes packets of them ([`Capture::consume`]).
    fn run(
        mut self,
        mut acc: Acc,
        stream: Box<dyn BulkStream>,
        link: &mut Link,
        sink: &PacketSink,
        stop: &AtomicBool,
    ) -> Result<()> {
        sink.send(Packet::header());
        let backlog = Backlog::default();
        let signals = Signals::default();
        let (left, fit) = std::thread::scope(|scope| {
            let consumer = scope.spawn(|| Self::consume(&mut acc, &backlog, &signals, sink));
            let r = self.take(stream, link, &backlog, &signals, stop);
            if matches!(r.0, Left::Stopped) {
                signals.stopped.store(true, Ordering::SeqCst);
            }
            backlog.close();
            let _ = consumer.join();
            r
        });
        self.finish(left, fit, &acc, backlog.peak())
    }

    /// The consumer: each transfer through the accounting and out as
    /// packets, until the backlog is closed and empty.
    fn consume(acc: &mut Acc, backlog: &Backlog, signals: &Signals, sink: &PacketSink) {
        let unit = acc.unit();
        while let Some(data) = backlog.pop() {
            let waits = acc.has_trigger() && !acc.triggered();
            if signals.done.load(Ordering::SeqCst)
                || signals.deaf.load(Ordering::SeqCst)
                || signals.stopped.load(Ordering::SeqCst) && waits
            {
                continue;
            }
            let mut out = |o: Out<'_>| {
                let packet = match o {
                    Out::Samples(s) => Packet::logic(unit, s.to_vec()),
                    Out::Trigger => Packet::Trigger,
                };
                if !sink.send(packet) {
                    signals.deaf.store(true, Ordering::SeqCst);
                }
            };
            if acc.feed(&data, &mut out) {
                signals.done.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Takes transfers until the limit, the stop flag, the analyzer gone
    /// or its silence. Then the stop, before the transfers still queued
    /// are cancelled: they keep taking what the analyzer sends while it
    /// stops, where an analyzer left streaming into an endpoint nobody
    /// reads resets itself off the bus.
    fn take(
        &mut self,
        stream: Box<dyn BulkStream>,
        link: &mut Link,
        backlog: &Backlog,
        signals: &Signals,
        stop: &AtomicBool,
    ) -> (Left, RateFit) {
        // How long a run may bring nothing: until the last transfer of the
        // ring has timed out in C, which then arms the analyzer again, and
        // half a second at least.
        let start_wait = protocol::xfer_timeout(self.duration_ms, self.ring.saturating_sub(1))
            .max(protocol::START_WAIT_FLOOR);
        // The silence that ends a capture: the C driver's second, and three
        // times what a transfer takes to fill where a `transfer_size` makes
        // that longer (64 MiB at 20 MHz with 16 channels are 1.6 s).
        let idle_limit = protocol::STREAM_IDLE.max(Duration::from_millis(3 * self.duration_ms));
        let mut stream = Some(stream);
        let mut in_flight = self.ring;
        let mut raw = 0u64;
        let mut fit = RateFit::default();
        let mut run_at = Instant::now();
        let mut last = run_at;
        let mut started = false;
        let left = loop {
            if signals.done.load(Ordering::SeqCst) {
                break Left::Done;
            }
            if stop.load(Ordering::SeqCst) || signals.deaf.load(Ordering::SeqCst) {
                break Left::Stopped;
            }
            if in_flight == 0 {
                break Left::RingDone;
            }
            let Some(s) = stream.as_mut() else { break Left::Stopped };
            match s.next(POLL) {
                Ok(data) if !data.is_empty() => {
                    last = Instant::now();
                    started = true;
                    raw += data.len() as u64;
                    fit.add(last.duration_since(run_at).as_micros() as f64, data.len() as u64);
                    // The transfer goes back in only while those in flight
                    // do not cover the capture.
                    let others = in_flight - 1;
                    if self.need_raw != 0 && raw + (others * self.size) as u64 >= self.need_raw {
                        in_flight = others;
                        s.set_depth(in_flight);
                    }
                    let waiting = backlog.push(data);
                    if waiting > protocol::MAX_BACKLOG_BYTES {
                        log::error!(
                            target: LOG_TARGET,
                            "{} MiB of samples wait to be taken: the analyzer sends them faster \
                             than they are written.",
                            waiting >> 20
                        );
                        // What waits is not worth its time: samples are
                        // already lost behind it.
                        signals.deaf.store(true, Ordering::SeqCst);
                        break Left::Failed(
                            "host-too-slow",
                            Error::Device(format!(
                                "the analyzer sends samples faster than they are taken ({} MiB \
                                 were waiting): a lower samplerate, fewer channels or a faster \
                                 output keeps up",
                                waiting >> 20
                            )),
                        );
                    }
                    continue;
                }
                Ok(_) | Err(Error::Timeout) => {}
                Err(Error::Disconnected) => break Left::Gone,
                Err(e) => break Left::Failed("usb-error", e),
            }
            let idle = last.elapsed();
            if started {
                if idle > idle_limit {
                    log::error!(target: LOG_TARGET, "acquisition stall: aborting capture.");
                    break Left::Failed(
                        "stall",
                        Error::Device(format!(
                            "the analyzer sent no samples for {} s",
                            idle_limit.as_secs()
                        )),
                    );
                }
            } else if idle >= start_wait {
                if self.rearms > 0 {
                    log::error!(target: LOG_TARGET, "acquisition stall: aborting capture.");
                    break Left::Failed(
                        "stall",
                        Error::device("the analyzer sent no samples, also when started again"),
                    );
                }
                log::warn!(target: LOG_TARGET, "USB stream did not start; re-arming.");
                // The transfers are cancelled before the stop here.
                stream = None;
                match self.rearm(link) {
                    Ok(s) => stream = Some(s),
                    Err(e) => break Left::Failed("rearm", e),
                }
                in_flight = self.ring;
                raw = 0;
                fit = RateFit::default();
                run_at = Instant::now();
                last = run_at;
            }
        };
        if !matches!(left, Left::Gone) {
            let _ = link.stop(protocol::STOP_TRIES);
        }
        drop(stream);
        (left, fit)
    }

    /// How the capture ended, for the caller and for the log: libslogic's
    /// report line, an error when the capture failed.
    fn finish(&self, left: Left, fit: RateFit, acc: &Acc, backlog_peak: usize) -> Result<()> {
        let (end, outcome) = match left {
            Left::Failed(reason, e) => (End::Error(reason), Err(e)),
            Left::Gone => (End::Error("no-device"), Err(Error::Disconnected)),
            _ if acc.has_trigger() && !acc.triggered() => (End::NoTrigger, Ok(())),
            _ if self.limit == 0 || acc.done() => (End::Ok, Ok(())),
            Left::Stopped => (End::Stopped, Ok(())),
            _ => (
                End::Error("short"),
                Err(Error::Device(format!(
                    "the capture ended with {} of {} samples",
                    acc.delivered(),
                    self.limit
                ))),
            ),
        };
        let report = Report {
            model: self.model,
            config: self.config,
            end,
            samples: acc.delivered(),
            limit: self.limit,
            fit,
            size: self.size,
            ring: self.ring,
            rearms: self.rearms,
            trigger: acc.triggered().then(|| acc.trigger_index()),
            backlog_peak,
        };
        if let Some((mbps, _)) = fit.get()
            && fit.count() >= 3
            && mbps < 0.9 * report.expected_mbps()
        {
            log::warn!(
                target: LOG_TARGET,
                "USB link slower than the analyzer ({mbps:.1} of {:.1} MB/s); drained at the \
                 host's pace.",
                report.expected_mbps()
            );
        }
        if matches!(end, End::Error(_)) {
            log::error!(target: LOG_TARGET, "{}", report.line());
        } else {
            log::info!(target: LOG_TARGET, "{}", report.line());
        }
        outcome
    }
}

#[cfg(test)]
mod tests;
