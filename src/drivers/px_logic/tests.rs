//! Tests of the driver against an analyzer made of a few lines: what it
//! sends, in which order, and what it makes of the samples.

use super::*;
use crate::core::trigger::{TriggerCondition, TriggerStage};
use crate::usb::ControlRequest;
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::Receiver;

/// What the analyzer is and does, shared with the test.
#[derive(Default)]
struct State {
    /// Every transfer, as a line.
    log: Vec<String>,
    manufacturer: &'static str,
    variant: u32,
    mcu: u32,
    /// The version an uploaded image gives the MCU at its restart.
    flashes_to: u32,
    /// An MCU image went in.
    uploaded: bool,
    /// Bitstream stages taken.
    stages: usize,
    regs: BTreeMap<u32, u32>,
    answer: Option<[u8; 16]>,
    /// The trigger status of each poll in turn; the last one stays.
    status: VecDeque<[u8; 16]>,
    /// What the sample stream gives, in order; then silence.
    transfers: VecDeque<Result<Vec<u8>>>,
    /// Interface 0 is claimed through one of the handles.
    claimed: bool,
    /// How the analyzer takes an MCU image.
    mcu_upload: McuFault,
}

/// How the analyzer takes an MCU image.
#[derive(Clone, Copy, Debug, Default)]
enum McuFault {
    /// At once.
    #[default]
    Whole,
    /// After this long: whole when the transfer's timeout is longer, none
    /// of it otherwise.
    Late(Duration),
    /// This many bytes, then no more until the timeout, counted as nusb's
    /// backend does.
    Takes(usize),
    /// A part, then no more until the timeout, uncounted as libusb's
    /// backend does.
    TimesOut,
}

/// One open handle of the analyzer.
struct Analyzer {
    info: UsbDeviceInfo,
    state: Arc<Mutex<State>>,
    holds: bool,
}

fn info(port: u8) -> UsbDeviceInfo {
    UsbDeviceInfo {
        vendor_id: protocol::VID,
        product_id: protocol::PID,
        bus: 2,
        address: 7,
        ports: vec![1, port],
        ..UsbDeviceInfo::default()
    }
}

/// A Logic 32 with current firmware and a blank FPGA at port `1.port`.
fn analyzer(port: u8) -> (Box<dyn Transport>, Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(State {
        manufacturer: "PX",
        mcu: protocol::MCU_FW_VERSION,
        flashes_to: protocol::MCU_FW_VERSION,
        ..State::default()
    }));
    (handle(port, &state), state)
}

fn handle(port: u8, state: &Arc<Mutex<State>>) -> Box<dyn Transport> {
    Box::new(Analyzer { info: info(port), state: Arc::clone(state), holds: false })
}

fn taken(state: &Arc<Mutex<State>>) -> Vec<String> {
    std::mem::take(&mut state.lock().unwrap().log)
}

/// The stand-in of a firmware file: its name, over and over.
#[allow(clippy::unnecessary_wraps)]
fn firmware(name: &str) -> Result<Vec<u8>> {
    Ok(name.bytes().cycle().take(5000).collect())
}

fn string(text: &str) -> Vec<u8> {
    let mut d = vec![2 + 2 * text.len() as u8, 3];
    d.extend(text.bytes().flat_map(|b| [b, 0]));
    d
}

fn status(pos_real: u32) -> [u8; 16] {
    let mut s = [0u8; 16];
    s[12..].copy_from_slice(&pos_real.to_le_bytes());
    s
}

impl Drop for Analyzer {
    fn drop(&mut self) {
        if self.holds {
            self.state.lock().unwrap().claimed = false;
        }
    }
}

impl Transport for Analyzer {
    fn info(&self) -> &UsbDeviceInfo {
        &self.info
    }
    fn set_configuration(&mut self, _configuration: u8) -> Result<()> {
        Ok(())
    }
    fn string_indexes(&mut self) -> Result<[u8; 3]> {
        Ok([1, 2, 3])
    }
    fn link_speed(&mut self) -> Option<Speed> {
        Some(Speed::High)
    }
    fn clear_halt(&mut self, endpoint: u8) -> Result<()> {
        self.state.lock().unwrap().log.push(format!("clear {endpoint:02x}"));
        Ok(())
    }
    fn claim_interface(&mut self, interface: u8) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        s.log.push(format!("claim {interface}"));
        if s.claimed && !self.holds {
            return Err(Error::Busy);
        }
        s.claimed = true;
        self.holds = true;
        Ok(())
    }
    fn release_interface(&mut self, _interface: u8) -> Result<()> {
        if std::mem::take(&mut self.holds) {
            let mut s = self.state.lock().unwrap();
            s.claimed = false;
            s.log.push("release".into());
        }
        Ok(())
    }
    fn reset(&mut self) -> Result<()> {
        Ok(())
    }
    fn max_packet_size(&mut self, _endpoint: u8) -> Result<usize> {
        Ok(512)
    }
    fn interfaces(&mut self) -> Result<Vec<crate::usb::InterfaceDesc>> {
        Ok(Vec::new())
    }
    fn control_out(&mut self, _r: ControlRequest, _d: &[u8], _t: Duration) -> Result<()> {
        Err(Error::device("stalled"))
    }
    /// The strings, and the trigger status.
    fn control_in(&mut self, r: ControlRequest, _len: usize, _t: Duration) -> Result<Vec<u8>> {
        let mut s = self.state.lock().unwrap();
        if r.request == protocol::REQ_TRIGGER_STATUS {
            s.log.push("status".into());
            let now =
                if s.status.len() > 1 { s.status.pop_front() } else { s.status.front().copied() };
            return Ok(now.unwrap_or_default().to_vec());
        }
        s.log.push(format!("string {:#06x}", r.value));
        match r.value {
            0x0300 => Ok(vec![4, 3, 0x09, 0x04]),
            0x0301 => Ok(string(s.manufacturer)),
            0x0303 => Ok(string("SN42")),
            _ => Err(Error::device("stalled")),
        }
    }
    fn bulk_out(&mut self, endpoint: u8, data: &[u8], t: Duration) -> Result<usize> {
        let mut s = self.state.lock().unwrap();
        if endpoint == protocol::EP_FWRAM {
            let bank = s.regs.get(&protocol::REG_FWRAM_WRITE_BANK).copied().unwrap_or(9);
            let start = s.regs.get(&protocol::REG_FWRAM_WRITE_START).copied().unwrap_or(9);
            let end = s.regs.get(&protocol::REG_FWRAM_WRITE_END).copied().unwrap_or(9);
            assert_eq!(end as usize, data.len(), "the window's length is the image's");
            let name: String =
                data.iter().take_while(|b| **b != b'.').map(|b| char::from(*b)).collect();
            s.log.push(format!(
                "upload bank {bank} at {start:#x}: {} of {name}, ends {:02x}",
                data.len(),
                data[data.len() - 1]
            ));
            if bank == 0 {
                match s.mcu_upload {
                    McuFault::Whole => {}
                    McuFault::Late(late) if t > late => {}
                    McuFault::Late(_) | McuFault::TimesOut => {
                        s.log.push(format!("timed out after {} ms", t.as_millis()));
                        return Err(Error::Timeout);
                    }
                    McuFault::Takes(n) => {
                        s.log.push(format!("took {n}"));
                        return Ok(n);
                    }
                }
                s.uploaded = true;
            } else {
                s.stages += 1;
                if s.stages == 2 {
                    s.regs.retain(|a, _| *a >= 0x2000);
                }
            }
            return Ok(data.len());
        }
        assert_eq!((endpoint, data.len()), (protocol::EP_REG_OUT, 16));
        let word = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
        let (key, address, value) = (word(0), word(8), word(12));
        assert_eq!(word(4), 8);
        let read = key == 0xfefe_0001;
        let fpga = s.stages >= 2;
        let out = if read {
            s.log.push(format!("r {address:04x}"));
            match address {
                protocol::REG_MCU_FW_VERSION => s.mcu,
                protocol::REG_DEV_VARIANT => s.variant,
                a if a < 0x2000 && !fpga => u32::MAX,
                a => s.regs.get(&a).copied().unwrap_or(0),
            }
        } else {
            s.log.push(format!("w {address:04x} {value:x}"));
            s.regs.insert(address, value);
            if address == protocol::REG_MCU_RESET {
                if std::mem::take(&mut s.uploaded) {
                    s.mcu = s.flashes_to;
                }
                // The MCU restarts and answers nothing.
                return Ok(16);
            }
            0xfefe_fefe
        };
        let mut a = [0u8; 16];
        a[..12].copy_from_slice(&data[..12]);
        a[12..].copy_from_slice(&out.to_le_bytes());
        s.answer = Some(a);
        Ok(16)
    }
    fn bulk_in(&mut self, endpoint: u8, len: usize, _t: Duration) -> Result<Vec<u8>> {
        assert_eq!((endpoint, len), (protocol::EP_REG_IN, 16));
        self.state.lock().unwrap().answer.take().map(|a| a.to_vec()).ok_or(Error::Disconnected)
    }
    fn interrupt_out(&mut self, _e: u8, data: &[u8], _t: Duration) -> Result<usize> {
        Ok(data.len())
    }
    fn interrupt_in(&mut self, _e: u8, _l: usize, _t: Duration) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn bulk_in_stream(
        &mut self,
        endpoint: u8,
        size: usize,
        depth: usize,
    ) -> Result<Box<dyn BulkStream>> {
        self.state.lock().unwrap().log.push(format!("stream {endpoint:02x} {depth}x{size}"));
        Ok(Box::new(Samples(Arc::clone(&self.state))))
    }
}

struct Samples(Arc<Mutex<State>>);

impl BulkStream for Samples {
    fn next(&mut self, timeout: Duration) -> Result<Vec<u8>> {
        let next = self.0.lock().unwrap().transfers.pop_front();
        next.unwrap_or_else(|| {
            std::thread::sleep(timeout.min(Duration::from_millis(1)));
            Err(Error::Timeout)
        })
    }
}

/// An open Logic 32 whose FPGA runs.
fn open_32(port: u8) -> (PxLogicDevice, Arc<Mutex<State>>) {
    let (t, state) = analyzer(port);
    state.lock().unwrap().stages = 2;
    let mut dev = PxLogicDevice::on_transport(t, firmware).unwrap();
    dev.open().unwrap();
    taken(&state);
    (dev, state)
}

fn until_end(rx: &Receiver<(usize, Packet)>) -> Vec<Packet> {
    let mut out = Vec::new();
    loop {
        let (_, p) = rx.recv_timeout(Duration::from_secs(10)).expect("the capture ends");
        match p {
            Packet::Header { .. } => {}
            Packet::End => return out,
            other => out.push(other),
        }
    }
}

fn capture(dev: &mut PxLogicDevice) -> Vec<Packet> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1024);
    dev.start(PacketSink::new(tx, 0)).unwrap();
    let packets = until_end(&rx);
    dev.stop().unwrap();
    packets
}

/// `frames` frames of channels 0 and 1 of a counter from `first`.
fn stripes(first: u64, frames: u64) -> Vec<u8> {
    let mut out = Vec::new();
    for f in 0..frames {
        for c in 0..2 {
            let w = (0..64).fold(0u64, |w, k| w | ((first + f * 64 + k) >> c & 1) << k);
            out.extend_from_slice(&w.to_le_bytes());
        }
    }
    out
}

const SCAN: [&str; 8] = [
    "string 0x0300",
    "string 0x0301",
    "string 0x0300",
    "string 0x0303",
    "claim 0",
    "r 2058",
    "r 2034",
    "release",
];

#[test]
fn the_scan_reads_strings_variant_and_version_and_keeps_nothing() {
    let (t, state) = analyzer(1);
    drop(t);
    let scan = || scan_on(vec![info(1)], |_| Ok(handle(1, &state)), firmware);
    let first = scan();
    assert_eq!(first.len(), 1);
    assert_eq!(taken(&state), SCAN);
    assert!(!state.lock().unwrap().claimed, "the scan left the analyzer claimed");
    assert_eq!(Arc::strong_count(&state), 1, "the scanned device holds a handle of the analyzer");
    let i = first[0].info();
    assert_eq!(
        (i.vendor.as_str(), i.model.as_str(), i.serial.as_str()),
        ("PX", "Logic 32", "SN42")
    );
    assert_eq!(i.conn.as_deref(), Some("2.7"));
    assert_eq!(first[0].channels().len(), 34);
    let groups: Vec<&str> = first[0].channel_groups().iter().map(|g| g.name.as_str()).collect();
    assert_eq!(groups, ["Logic", "PWM0", "PWM1"]);
    // A frontend scans again while the first scan's devices live.
    let second = scan();
    assert_eq!(second.len(), 1, "a rescan with the first device alive lost the analyzer");
    assert_eq!(Arc::strong_count(&state), 1);
}

#[test]
fn another_device_on_the_shared_id_is_left_alone() {
    let (t, state) = analyzer(2);
    drop(t);
    state.lock().unwrap().manufacturer = "obdev.at";
    assert!(scan_on(vec![info(2)], |_| Ok(handle(2, &state)), firmware).is_empty());
    // Its manufacturer string is read and nothing else: no claim.
    assert_eq!(taken(&state), ["string 0x0300", "string 0x0301"]);
    let mut other = info(2);
    other.vendor_id = 0x1234;
    assert!(scan_on(vec![other], |_| Ok(handle(2, &state)), firmware).is_empty());
    assert_eq!(taken(&state), Vec::<String>::new());
    state.lock().unwrap().manufacturer = "PX";
    state.lock().unwrap().variant = 4;
    assert!(scan_on(vec![info(2)], |_| Ok(handle(2, &state)), firmware).is_empty());
    assert!(!state.lock().unwrap().claimed);
}

#[test]
fn other_mcu_firmware_is_uploaded_once_for_an_analyzer() {
    let (t, state) = analyzer(3);
    drop(t);
    {
        let mut s = state.lock().unwrap();
        s.mcu = 0x5690_0027;
        // The image does not give the version the driver wants.
        s.flashes_to = 0x5690_0026;
    }
    let scan = || scan_on(vec![info(3)], |_| Ok(handle(3, &state)), firmware);
    let first = scan();
    assert_eq!(first.len(), 1);
    assert!(first[0].restarted);
    let log = taken(&state);
    assert_eq!(
        log[6..],
        [
            "r 2034",
            "w 2018 c000",
            "w 201c c000",
            "w 2020 0",
            "clear 03",
            "upload bank 0 at 0xc000: 49152 of px-logic-mcu, ends ff",
            "w 2030 0",
            "release"
        ]
    );
    assert_eq!(state.lock().unwrap().mcu, 0x5690_0026);
    // The next scan finds the version still not the driver's: the same
    // file is not uploaded again, and the analyzer is not listed.
    assert!(scan().is_empty());
    let log = taken(&state);
    assert_eq!(log[6..], ["r 2034", "release"]);
    // On another port the file is new to the analyzer there.
    let (t, other) = analyzer(4);
    drop(t);
    other.lock().unwrap().mcu = 0x5690_0027;
    assert_eq!(scan_on(vec![info(4)], |_| Ok(handle(4, &other)), firmware).len(), 1);
    assert_eq!(other.lock().unwrap().mcu, protocol::MCU_FW_VERSION);
}

/// The MCU upload's transactions, at the first of a scan's.
const MCU_UPLOAD: [&str; 6] = [
    "r 2034",
    "w 2018 c000",
    "w 201c c000",
    "w 2020 0",
    "clear 03",
    "upload bank 0 at 0xc000: 49152 of px-logic-mcu, ends ff",
];

#[test]
fn a_slow_mcu_upload_is_waited_for() {
    let (t, state) = analyzer(7);
    drop(t);
    {
        let mut s = state.lock().unwrap();
        s.mcu = 0x5690_0027;
        // Ten times what the C driver waits.
        s.mcu_upload = McuFault::Late(Duration::from_secs(1));
    }
    let first = scan_on(vec![info(7)], |_| Ok(handle(7, &state)), firmware);
    assert_eq!(first.len(), 1);
    assert!(first[0].restarted);
    let log = taken(&state);
    assert_eq!(log[6..12], MCU_UPLOAD);
    assert_eq!(log[12..], ["w 2030 0", "release"]);
    assert_eq!(state.lock().unwrap().mcu, protocol::MCU_FW_VERSION);
}

#[test]
fn a_partly_sent_mcu_image_is_not_restarted_nor_sent_again() {
    for (port, fault) in [(8, McuFault::Takes(20480)), (9, McuFault::TimesOut)] {
        let (t, state) = analyzer(port);
        drop(t);
        {
            let mut s = state.lock().unwrap();
            s.mcu = 0x5690_0027;
            s.mcu_upload = fault;
        }
        let scan = || scan_on(vec![info(port)], |_| Ok(handle(port, &state)), firmware);
        assert!(scan().is_empty(), "{fault:?}: an analyzer with part of an image was listed");
        let log = taken(&state);
        assert_eq!(log[6..12], MCU_UPLOAD, "{fault:?}");
        // No restart: the MCU goes on with the firmware it runs.
        let after = match fault {
            McuFault::Takes(n) => format!("took {n}"),
            _ => "timed out after 10000 ms".to_owned(),
        };
        assert_eq!(log[12..], [after.as_str(), "release"], "{fault:?}");
        assert_eq!(state.lock().unwrap().mcu, 0x5690_0027);
        // A frontend's next scan of the run reads the old version again
        // and does not upload again.
        assert!(scan().is_empty());
        assert_eq!(taken(&state)[6..], ["r 2034", "release"], "{fault:?}");
        assert!(!take_fpga_stale(&port_path(&info(port))), "no restart, no stale bitstream");
    }
}

#[test]
fn the_open_uploads_the_bitstream_a_blank_fpga_lacks() {
    let (t, state) = analyzer(5);
    let mut dev = PxLogicDevice::on_transport(t, firmware).unwrap();
    taken(&state);
    dev.open().unwrap();
    let log = taken(&state);
    assert_eq!(
        log[..12],
        [
            "claim 0",
            "r 0014",
            "w 2018 0",
            "w 201c 2000",
            "w 2020 4",
            "clear 03",
            "upload bank 4 at 0x0: 8192 of px-logic-fpga-stage1, ends 00",
            "w 2018 0",
            "w 201c 2000",
            "w 2020 4",
            "clear 03",
            "upload bank 4 at 0x0: 8192 of px-logic-fpga-stage2, ends 00",
        ]
    );
    // The sanity check, then the twelve settings.
    assert_eq!(log[12..15], ["r 0014", "r 0018", "r 0020"]);
    assert_eq!(log.len(), 15 + 12);
    // A blank FPGA's registers read 0 once it runs: 1 GHz.
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(1_000_000_000));
    assert_eq!(dev.get(&Key::OutputFrequency, Some("PWM1")).unwrap(), Value::F64(125e6));
    dev.close().unwrap();
    assert!(!state.lock().unwrap().claimed, "the close left the analyzer claimed");
    assert_eq!(taken(&state), ["release"]);
}

#[test]
fn a_running_fpga_keeps_its_bitstream_unless_the_mcu_restarted() {
    let (t, state) = analyzer(6);
    {
        let mut s = state.lock().unwrap();
        s.stages = 2;
        s.regs.extend([(protocol::REG_CLK_CONF, 7 | 8), (protocol::REG_CLK_DIV, 9)]);
    }
    let mut dev = PxLogicDevice::on_transport(t, firmware).unwrap();
    dev.open().unwrap();
    assert!(!taken(&state).iter().any(|l| l.starts_with("upload")));
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(10_000_000));
    assert_eq!(dev.get(&Key::ClockEdge, None).unwrap(), Value::Str("falling".into()));
    dev.close().unwrap();
    // A scan restarted the MCU at this port: the device a later scan made
    // knows nothing of it, and its open still loads the bitstream.
    uploads().push(Upload {
        port: "2-1.6".into(),
        image: String::new(),
        whole: true,
        fpga_stale: true,
    });
    let mut later = PxLogicDevice::on_transport(handle(6, &state), firmware).unwrap();
    later.open().unwrap();
    assert_eq!(taken(&state).iter().filter(|l| l.starts_with("upload bank 4")).count(), 2);
    later.close().unwrap();
    // Once is enough.
    let mut third = PxLogicDevice::on_transport(handle(6, &state), firmware).unwrap();
    third.open().unwrap();
    assert!(!taken(&state).iter().any(|l| l.starts_with("upload")));
}

#[test]
fn a_capture_writes_its_settings_and_sends_the_samples() {
    let (mut dev, state) = open_32(7);
    for pos in 2..32 {
        dev.enable_channel(pos, false).unwrap();
    }
    dev.set(&Key::Samplerate, &Value::U64(10_000_000), None).unwrap();
    dev.set(&Key::LimitSamples, &Value::U64(100), None).unwrap();
    {
        let mut s = state.lock().unwrap();
        s.status.extend([status(0), status(1)]);
        s.transfers.push_back(Ok(stripes(0, 2)));
    }
    let packets = capture(&mut dev);
    let log = taken(&state);
    // 24 writes of the setup, in the C driver's order, then STOP 0.
    assert_eq!(log[..2], ["w 0004 2edf", "w 0008 e0f"]);
    assert_eq!(log[6..9], ["w 0020 ffffffff", "w 001c 6000", "w 2008 6000"]);
    assert_eq!(log[22..25], ["w 0010 3", "w 0000 0", "w 0020 0"]);
    assert_eq!(log[25..], ["status", "status", "clear 82", "stream 82 32x24576"]);
    // No trigger is set: no marker, and every sample of the transfer,
    // which the session cuts at the limit.
    assert_eq!(packets.len(), 1);
    let Packet::Logic(l) = &packets[0] else { panic!("{packets:?}") };
    let (unit_size, data) = (&l.unit_size, &l.data);
    assert_eq!((*unit_size, data.len()), (1, 128));
    assert_eq!(data[..5], [0, 1, 2, 3, 0]);
}

fn rising(channel: usize) -> Trigger {
    Trigger {
        stages: vec![TriggerStage {
            conditions: vec![TriggerCondition {
                channel,
                matches: TriggerMatch::Rising,
                value: 0.0,
            }],
            ..TriggerStage::default()
        }],
        ..Trigger::default()
    }
}

#[test]
fn the_trigger_marker_goes_where_the_analyzer_says() {
    let (mut dev, state) = open_32(8);
    for pos in 2..32 {
        dev.enable_channel(pos, false).unwrap();
    }
    dev.set(&Key::Samplerate, &Value::U64(10_000_000), None).unwrap();
    dev.set(&Key::LimitSamples, &Value::U64(128), None).unwrap();
    dev.set(&Key::CaptureRatio, &Value::U64(50), None).unwrap();
    // A match on a channel that is not enabled is left out.
    let mut t = rising(1);
    t.stages[0].conditions.push(TriggerCondition {
        channel: 9,
        matches: TriggerMatch::One,
        value: 0.0,
    });
    dev.set_trigger(Some(t)).unwrap();
    {
        let mut s = state.lock().unwrap();
        s.status.push_back(status(64));
        s.transfers.extend([Ok(stripes(0, 1)), Ok(stripes(64, 1))]);
    }
    let packets = capture(&mut dev);
    let log = taken(&state);
    assert!(log.contains(&"w 2050 40".to_owned()), "the samples kept from before the trigger");
    assert!(log.contains(&"w 002c 2".to_owned()) && log.contains(&"w 0028 0".to_owned()));
    // The place is a transfer's first sample: the marker goes before it.
    assert!(matches!(packets[0], Packet::Logic(_)));
    assert!(matches!(packets[1], Packet::Trigger));
    assert!(matches!(packets[2], Packet::Logic(_)));
    assert_eq!(packets.len(), 3);
}

#[test]
fn a_capture_that_fails_says_so() {
    for (transfer, why) in [
        (Err(Error::device("stalled")), "stalled"),
        (Ok(vec![0; 20]), "part of a frame"),
        (Err(Error::Disconnected), "disconnected"),
    ] {
        let (mut dev, state) = open_32(9);
        dev.set(&Key::Samplerate, &Value::U64(10_000_000), None).unwrap();
        dev.set(&Key::LimitSamples, &Value::U64(1000), None).unwrap();
        {
            let mut s = state.lock().unwrap();
            s.status.push_back(status(1));
            s.transfers.push_back(transfer);
        }
        let packets = capture(&mut dev);
        let Some(Packet::Failed(e)) = packets.last() else { panic!("{why}: {packets:?}") };
        assert!(e.to_lowercase().contains(why), "{e}");
    }
}

#[test]
fn settings_are_checked_when_set() {
    let (mut dev, state) = open_32(10);
    let set = |dev: &mut PxLogicDevice, k: Key, v: Value, g: Option<&str>| dev.set(&k, &v, g);
    assert!(set(&mut dev, Key::Samplerate, Value::U64(3_000_000), None).is_err());
    assert!(set(&mut dev, Key::Samplerate, Value::U64(12_500_000), None).is_ok());
    assert!(set(&mut dev, Key::VoltageThreshold, Value::RangeF64(7.0, 7.0), None).is_err());
    assert!(set(&mut dev, Key::VoltageThreshold, Value::RangeF64(1.0, 2.0), None).is_ok());
    assert_eq!(dev.get(&Key::VoltageThreshold, None).unwrap(), Value::RangeF64(1.0, 1.0));
    assert!(set(&mut dev, Key::CaptureRatio, Value::U64(101), None).is_err());
    assert!(set(&mut dev, Key::ClockEdge, Value::Str("both".into()), None).is_err());
    assert!(set(&mut dev, Key::TriggerSlope, Value::Str("e".into()), None).is_ok());
    assert!(set(&mut dev, Key::Samplerate, Value::U64(1_000_000), Some("Logic")).is_err());
    assert!(dev.options(Some("Logic")).is_err());
    assert_eq!(dev.options(Some("PWM0")).unwrap().len(), 3);
    assert!(dev.options(Some("PWM2")).is_err());
    taken(&state);
    // Each PWM setting writes the whole output: off, period, duty, on.
    set(&mut dev, Key::OutputFrequency, Value::F64(1000.0), Some("PWM0")).unwrap();
    set(&mut dev, Key::DutyCycle, Value::F64(25.0), Some("PWM0")).unwrap();
    set(&mut dev, Key::Enabled, Value::Bool(true), Some("PWM0")).unwrap();
    assert_eq!(
        taken(&state),
        [
            "w 0040 0",
            "w 0044 1e847",
            "w 0048 0",
            "w 0040 0",
            "w 0044 1e847",
            "w 0048 7a12",
            "w 0040 0",
            "w 0044 1e847",
            "w 0048 7a12",
            "w 0040 1"
        ]
    );
    assert!(set(&mut dev, Key::OutputFrequency, Value::F64(0.0), Some("PWM1")).is_err());
    assert_eq!(taken(&state), Vec::<String>::new());
    // With no logic channel there is nothing to capture.
    for pos in 0..32 {
        dev.enable_channel(pos, false).unwrap();
    }
    let (tx, _rx) = std::sync::mpsc::sync_channel(4);
    assert!(dev.start(PacketSink::new(tx, 0)).is_err());
    assert_eq!(taken(&state), Vec::<String>::new());
}

#[test]
fn a_close_does_not_wait_on_a_queue_nobody_reads() {
    let (mut dev, state) = open_32(11);
    dev.set(&Key::Samplerate, &Value::U64(10_000_000), None).unwrap();
    {
        // No limit: the samples come on, and the queue of one packet is full.
        let mut s = state.lock().unwrap();
        s.status.push_back(status(1));
        s.transfers.extend((0..10_000).map(|_| Ok(vec![0u8; 256])));
    }
    crate::core::device::close_with_an_unread_queue(
        Box::new(dev),
        Duration::from_millis(100),
        Duration::from_secs(30),
    );
}
