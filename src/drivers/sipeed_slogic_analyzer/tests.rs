//! Tests of the driver against an analyzer made of a few lines: what it
//! sends, in which order, and what it makes of the samples.

use super::*;
use crate::core::trigger::{TriggerCondition, TriggerStage};
use crate::usb::ControlRequest;
use protocol::{Fail, SLOGIC16U3, SLOGIC32U3};
use std::collections::VecDeque;
use std::sync::mpsc::Receiver;

const SERIAL: &str = "202610230648";

/// What the analyzer is and does, shared with the test.
struct State {
    /// Every transfer, as a line.
    log: Vec<String>,
    /// The clock bases by index, in MHz.
    bases: Vec<u16>,
    base_index: u16,
    /// The mailbox command begun.
    aux: Option<u32>,
    payload: [u32; 4],
    /// Header reads that hold the ready bit back, for each command.
    busy: u32,
    busy_left: u32,
    /// A register write that fails: the address and the value.
    refuse: Option<(u16, u32)>,
    /// Runs that start nothing.
    swallow: u32,
    running: bool,
    /// What the sample stream gives while it runs, in order.
    transfers: VecDeque<Result<Vec<u8>>>,
    /// After those: a counter for ever, from this stream offset, or
    /// silence.
    endless: Option<u64>,
    /// Bytes of a partial word at the start of a run.
    head: usize,
    channels: u32,
}

struct Analyzer {
    info: UsbDeviceInfo,
    speed: Option<Speed>,
    state: Arc<Mutex<State>>,
}

fn analyzer(model: &Model, speed: Option<Speed>) -> (Box<dyn Transport>, Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(State {
        log: Vec::new(),
        bases: if model.product_id == 0x3032 { vec![1400, 800] } else { vec![800] },
        base_index: 0,
        aux: None,
        payload: [0; 4],
        busy: 0,
        busy_left: 0,
        refuse: None,
        swallow: 0,
        running: false,
        transfers: VecDeque::new(),
        endless: None,
        head: model.first_drop,
        channels: 16,
    }));
    let info = UsbDeviceInfo {
        vendor_id: protocol::VENDOR_ID,
        product_id: model.product_id,
        bus: 3,
        address: 9,
        ports: vec![1, 4],
        ..UsbDeviceInfo::default()
    };
    (Box::new(Analyzer { info, speed, state: Arc::clone(&state) }), state)
}

/// The transfers since the last call.
fn taken(state: &Arc<Mutex<State>>) -> Vec<String> {
    std::mem::take(&mut state.lock().unwrap().log)
}

/// `len` bytes of a run's stream from byte `offset`: the partial word,
/// then a counter, as wide as the mode.
fn stream(channels: u32, head: usize, offset: u64, len: usize) -> Vec<u8> {
    (offset..offset + len as u64)
        .map(|o| {
            let Some(b) = o.checked_sub(head as u64) else { return 0xee };
            match channels {
                4 => ((2 * b) & 0xf) as u8 | ((((2 * b) + 1) & 0xf) as u8) << 4,
                8 => b as u8,
                n => ((b / u64::from(n / 8)) >> (8 * (b % u64::from(n / 8)))) as u8,
            }
        })
        .collect()
}

impl State {
    fn base(&self) -> u16 {
        self.bases.get(usize::from(self.base_index)).copied().unwrap_or(0)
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
        self.speed
    }
    fn clear_halt(&mut self, endpoint: u8) -> Result<()> {
        self.state.lock().unwrap().log.push(format!("clear {endpoint:02x}"));
        Ok(())
    }
    fn claim_interface(&mut self, interface: u8) -> Result<()> {
        self.state.lock().unwrap().log.push(format!("claim {interface}"));
        Ok(())
    }
    fn release_interface(&mut self, _interface: u8) -> Result<()> {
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
    /// A register write.
    fn control_out(&mut self, r: ControlRequest, d: &[u8], _t: Duration) -> Result<()> {
        assert_eq!((r.request_type, r.request, r.index, d.len()), (0x40, 1, 0, 4));
        let value = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
        let mut s = self.state.lock().unwrap();
        s.log.push(format!("w {:04x} {value:x}", r.value));
        if s.refuse == Some((r.value, value)) {
            return Err(Error::device("stalled"));
        }
        match (r.value, value) {
            (protocol::R_CTRL, protocol::CTRL_RUN) => {
                if s.swallow > 0 {
                    s.swallow -= 1;
                } else {
                    s.running = true;
                }
            }
            (protocol::R_CTRL, protocol::CTRL_STOP) => s.running = false,
            (protocol::R_CTRL, _) => {
                s.running = false;
                s.base_index = 0;
            }
            (protocol::R_AUX, command) => {
                s.aux = Some(command);
                s.busy_left = s.busy;
                s.payload = [0; 4];
                if command == protocol::AUX_CMD_RATE {
                    s.payload[0] = u32::from(s.base()) << 16 | u32::from(s.base_index);
                }
            }
            (address, value) => {
                let word = usize::from(address - protocol::R_AUX_PAYLOAD) / 4;
                s.payload[word] = value;
                match (s.aux, word) {
                    (Some(protocol::AUX_CMD_RATE), 0) => {
                        s.base_index = value as u16;
                        s.payload[0] = u32::from(s.base()) << 16 | u32::from(s.base_index);
                    }
                    (Some(protocol::AUX_CMD_CHANNEL), _) => s.channels = value.count_ones(),
                    _ => {}
                }
            }
        }
        Ok(())
    }
    /// The string descriptors (the language table, then string 3), or a
    /// register read.
    fn control_in(&mut self, r: ControlRequest, len: usize, _t: Duration) -> Result<Vec<u8>> {
        let mut s = self.state.lock().unwrap();
        if r.request_type == 0 {
            s.log.push(format!("string {:#06x}", r.value));
            return match r.value {
                0x0300 => Ok(vec![4, 3, 0x09, 0x04]),
                0x0303 => {
                    let mut d = vec![2 + 2 * SERIAL.len() as u8, 3];
                    d.extend(SERIAL.bytes().flat_map(|b| [b, 0]));
                    Ok(d)
                }
                _ => Err(Error::device("stalled")),
            };
        }
        assert_eq!((r.request_type, r.request, r.index, len), (0x40, 0, 0, 4));
        s.log.push(format!("r {:04x}", r.value));
        let value = match r.value {
            protocol::R_AUX if s.busy_left > 0 => {
                s.busy_left -= 1;
                0
            }
            // As a 16U3 answers: the register's length in bytes, not
            // rounded to words, and the command again.
            protocol::R_AUX => {
                let command = s.aux.unwrap_or(0);
                let len = match command {
                    protocol::AUX_CMD_RATE => 8,
                    protocol::AUX_CMD_TEST => 1,
                    _ => 2,
                };
                1 << 16 | len << 9 | command
            }
            address => s.payload[usize::from(address - protocol::R_AUX_PAYLOAD) / 4],
        };
        Ok(value.to_le_bytes().to_vec())
    }
    fn bulk_out(&mut self, _e: u8, data: &[u8], _t: Duration) -> Result<usize> {
        Ok(data.len())
    }
    /// The drain at the open: nothing is left in the endpoint.
    fn bulk_in(&mut self, endpoint: u8, len: usize, _t: Duration) -> Result<Vec<u8>> {
        self.state.lock().unwrap().log.push(format!("drain {endpoint:02x} {len}"));
        Err(Error::Timeout)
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
        Ok(Box::new(Samples { state: Arc::clone(&self.state), size }))
    }
}

struct Samples {
    state: Arc<Mutex<State>>,
    size: usize,
}

impl BulkStream for Samples {
    fn next(&mut self, timeout: Duration) -> Result<Vec<u8>> {
        let mut s = self.state.lock().unwrap();
        if s.running {
            if let Some(t) = s.transfers.pop_front() {
                return t;
            }
            if let Some(offset) = s.endless {
                s.endless = Some(offset + self.size as u64);
                return Ok(stream(s.channels, s.head, offset, self.size));
            }
        }
        drop(s);
        std::thread::sleep(timeout.min(Duration::from_millis(2)));
        Err(Error::Timeout)
    }
    fn set_depth(&mut self, depth: usize) {
        self.state.lock().unwrap().log.push(format!("depth {depth}"));
    }
}

/// An open 16U3 on a USB 2 link, as the emulator's, that streams its
/// counter for as long as it runs.
fn open_16u3() -> (SlogicDevice, Arc<Mutex<State>>) {
    open(&SLOGIC16U3, Some(Speed::High))
}

fn open(model: &Model, speed: Option<Speed>) -> (SlogicDevice, Arc<Mutex<State>>) {
    let (t, state) = analyzer(model, speed);
    let mut dev = SlogicDevice::from_transport(t).unwrap();
    dev.open().unwrap();
    state.lock().unwrap().endless = Some(0);
    taken(&state);
    (dev, state)
}

/// Runs a capture to its end and gives its packets, the header left out.
fn capture(dev: &mut SlogicDevice) -> Vec<Packet> {
    let (tx, rx) = std::sync::mpsc::sync_channel(4096);
    dev.start(PacketSink::new(tx, 0)).unwrap();
    let packets = until_end(&rx);
    dev.stop().unwrap();
    packets
}

fn until_end(rx: &Receiver<(usize, Packet)>) -> Vec<Packet> {
    let mut out = Vec::new();
    loop {
        let (_, p) = rx.recv_timeout(Duration::from_secs(20)).expect("the capture ends");
        match p {
            Packet::Header { .. } => {}
            Packet::End => {
                out.push(Packet::End);
                return out;
            }
            other => out.push(other),
        }
    }
}

/// The samples of a capture's logic packets, each as a number, with the
/// place of the trigger among them.
fn samples(packets: &[Packet]) -> (Vec<u32>, Option<usize>) {
    let mut out = Vec::new();
    let mut trigger = None;
    for p in packets {
        match p {
            Packet::Logic(l) => out.extend(
                l.data
                    .chunks(l.unit_size)
                    .map(|c| c.iter().rev().fold(0, |v, b| v << 8 | u32::from(*b))),
            ),
            Packet::Trigger => trigger = Some(out.len()),
            _ => {}
        }
    }
    (out, trigger)
}

fn failure(packets: &[Packet]) -> Option<&str> {
    packets.iter().find_map(|p| match p {
        Packet::Failed(why) => Some(why.as_str()),
        _ => None,
    })
}

fn trigger(conditions: &[(usize, TriggerMatch)]) -> Trigger {
    Trigger {
        stages: vec![TriggerStage {
            conditions: conditions
                .iter()
                .map(|(channel, matches)| TriggerCondition {
                    channel: *channel,
                    matches: *matches,
                    value: 0.0,
                })
                .collect(),
            ..TriggerStage::default()
        }],
        ..Trigger::default()
    }
}

#[allow(clippy::needless_pass_by_value)]
fn set(dev: &mut SlogicDevice, key: Key, value: Value) -> Result<()> {
    dev.set(&key, &value, None)
}

/// The writes of a log, without the reads.
fn writes(log: &[String]) -> Vec<&str> {
    log.iter().map(String::as_str).filter(|l| !l.starts_with("r ")).collect()
}

#[test]
fn the_scan_reads_the_serial_and_claims_nothing() {
    let (t, state) = analyzer(&SLOGIC16U3, Some(Speed::Super));
    let dev = SlogicDevice::from_transport(t).unwrap();
    assert_eq!(taken(&state), ["string 0x0300", "string 0x0303"]);
    let info = dev.info();
    assert_eq!(
        (info.vendor.as_str(), info.model.as_str(), info.serial.as_str()),
        ("(5G)", "SLogic16 U3", SERIAL)
    );
    assert_eq!(info.conn, None);
    assert_eq!(dev.channels().len(), 16);
    assert_eq!(dev.channel_groups()[0].name, "LA");
    // Another device is none of this driver's, the Combo 8 too.
    for (vendor_id, product_id) in [(0x359f, 0x3000), (0x359f, 0x0300), (0x1234, 0x3031)] {
        let (mut t, _) = analyzer(&SLOGIC16U3, None);
        let info = UsbDeviceInfo { vendor_id, product_id, ..t.info().clone() };
        t = Box::new(Analyzer { info, speed: None, state: Arc::new(Mutex::new(blank())) });
        assert!(SlogicDevice::from_transport(t).is_err());
    }
}

/// The scan's device keeps nothing of the analyzer: a frontend that keeps
/// it while it scans again must find the analyzer free.
#[test]
fn a_scanned_device_holds_no_handle() {
    let (mut t, state) = analyzer(&SLOGIC16U3, Some(Speed::Super));
    let dev = SlogicDevice::probe(t.as_mut()).unwrap();
    drop(t);
    assert!(dev.pending.is_none());
    assert_eq!(Arc::strong_count(&state), 1, "the scanned device holds the analyzer");
    assert_eq!(dev.info().serial, SERIAL);
    assert_eq!(dev.info().vendor, "(5G)");
}

fn blank() -> State {
    let (_, state) = analyzer(&SLOGIC16U3, None);
    Arc::try_unwrap(state).ok().expect("one owner").into_inner().unwrap()
}

#[test]
fn the_link_names_the_device_and_holds_its_rates() {
    let cases: [(&Model, Option<Speed>, &str, u64); 8] = [
        (&SLOGIC16U3, Some(Speed::Super), "(5G)", 200),
        (&SLOGIC16U3, Some(Speed::SuperPlus), "(10G)", 200),
        (&SLOGIC16U3, Some(Speed::High), "(480M)", 20),
        (&SLOGIC16U3, Some(Speed::Full), "(12M)", 20),
        (&SLOGIC16U3, None, "", 200),
        (&SLOGIC32U3, Some(Speed::SuperPlus), "(10G)", 200),
        (&SLOGIC32U3, Some(Speed::Super), "(5G)", 100),
        (&SLOGIC32U3, Some(Speed::High), "(480M)", 10),
    ];
    for (model, speed, tag, mhz) in cases {
        let (t, _) = analyzer(model, speed);
        let dev = SlogicDevice::from_transport(t).unwrap();
        assert_eq!(dev.info().vendor, tag, "{} {speed:?}", model.name);
        // The fastest rate of all the channels on the link is the default.
        assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(mhz * 1_000_000));
        let ValueList::U64(rates) = dev.list(&Key::Samplerate, None).unwrap() else { panic!() };
        assert_eq!(rates.last(), Some(&(mhz * 1_000_000)));
        assert_eq!(rates[0], 5_000_000);
    }
    // Four channels: 800 MHz on a 16U3, 1400 on a 32U3 at 10 Gbit/s and
    // 800 at 5.
    assert_eq!(protocol::link_max_rate(&SLOGIC16U3, 4, Some(Speed::Super)), 800_000_000);
    assert_eq!(protocol::link_max_rate(&SLOGIC32U3, 4, Some(Speed::SuperPlus)), 1_400_000_000);
    assert_eq!(protocol::link_max_rate(&SLOGIC32U3, 4, Some(Speed::Super)), 800_000_000);
    assert_eq!(protocol::link_max_rate(&SLOGIC16U3, 4, Some(Speed::High)), 80_000_000);
    assert_eq!(protocol::link_max_rate(&SLOGIC16U3, 5, Some(Speed::Super)), 0);
    assert_eq!(protocol::link_name(Some(Speed::Super)), "SUPER(USB3-5G)");
    assert_eq!(protocol::link_name(None), "unknown");
}

#[test]
fn a_firmware_older_than_the_vendors_software_asks_for_is_told() {
    // The serial number is the firmware's build time.
    assert!(SLOGIC16U3.firmware_is_old("202512191855"));
    assert!(!SLOGIC16U3.firmware_is_old("202610230557"));
    assert!(!SLOGIC16U3.firmware_is_old("202610230648"));
    assert!(!SLOGIC16U3.firmware_is_old("202611120832"));
    assert!(SLOGIC32U3.firmware_is_old("202610120954"));
    assert!(!SLOGIC32U3.firmware_is_old("202610150528"));
    // The owner is told where the update is, for the analyzer at hand.
    let advice = SLOGIC16U3.firmware_advice("202512191855").unwrap();
    assert_eq!(
        advice,
        "firmware 202512191855 is older than 202610230557, the oldest this driver is known to \
         work with: a capture may run with the samplerate or the channels of the one before it. \
         Update it with the vendor's tool, in a browser, at \
         https://slogic.sipeed.com/ota/index.html (the firmware files are at \
         https://dl.sipeed.com/SLogic/SLogic16U3/4_Firmware/)."
    );
    assert!(
        SLOGIC32U3
            .firmware_advice("202610120954")
            .unwrap()
            .contains("https://dl.sipeed.com/SLogic/SLogic32U3/4_Firmware/")
    );
    assert_eq!(SLOGIC16U3.firmware_advice("202610230557"), None);
    assert_eq!(SLOGIC16U3.firmware_advice("not a build time"), None);
    // What is no build time says nothing.
    for serial in ["", "2025", "PyZzCBfPPm6l", "2025121918550"] {
        assert!(!SLOGIC16U3.firmware_is_old(serial), "{serial}");
    }
}

#[test]
fn the_open_brings_the_analyzer_to_rest() {
    let (t, state) = analyzer(&SLOGIC16U3, Some(Speed::High));
    let mut dev = SlogicDevice::from_transport(t).unwrap();
    taken(&state);
    set(&mut dev, Key::VoltageThreshold, Value::RangeF64(1.0, 1.0)).unwrap();
    dev.open().unwrap();
    // A stop, the halt cleared, the endpoint read dry, a reset.
    assert_eq!(
        taken(&state),
        ["claim 0", "w 0004 0", "clear 82", "drain 82 65536", "w 0004 2", "w 0004 0"]
    );
    // The open sets the threshold back, as the C does.
    assert_eq!(
        dev.get(&Key::VoltageThreshold, None).unwrap(),
        Value::RangeF64(DEFAULT_THRESHOLD, DEFAULT_THRESHOLD)
    );
    // A second open sends nothing.
    dev.open().unwrap();
    assert_eq!(taken(&state), Vec::<String>::new());
}

#[test]
fn a_capture_sends_what_the_c_driver_sends() {
    let (mut dev, state) = open_16u3();
    set(&mut dev, Key::LimitSamples, Value::U64(1000)).unwrap();
    let packets = capture(&mut dev);
    // The sequence of the emulator's golden, `default-capture.tx`.
    assert_eq!(
        taken(&state),
        [
            "w 0004 0",
            "w 0004 2",
            "w 0004 0",
            "clear 82",
            "w 0004 0",
            "w 000c 1",
            "r 000c",
            "r 0010",
            "w 0010 ffff",
            "r 0010",
            "w 000c 2",
            "r 000c",
            "r 0010",
            "r 0014",
            "w 0010 3200000",
            "w 0014 27",
            "r 0010",
            "r 0014",
            "w 000c 3",
            "r 000c",
            "r 0010",
            "w 0010 105",
            "r 0010",
            "w 000c 5",
            "r 000c",
            "r 0010",
            "w 0010 0",
            "r 0010",
            // One transfer holds the 2004 bytes; it goes in before the run.
            "stream 82 1x32768",
            "w 0004 1",
            "depth 0",
            "w 0004 0",
        ]
    );
    // The partial word is dropped, and the limit is kept to the sample.
    let (got, trigger) = samples(&packets);
    assert_eq!(got, (0..1000).collect::<Vec<u32>>());
    assert_eq!(trigger, None);
    assert!(matches!(&packets[0], Packet::Logic(l) if l.unit_size == 2));
    assert_eq!(packets.last(), Some(&Packet::End));
    assert_eq!(failure(&packets), None);
}

#[test]
fn a_capture_with_a_limit_asks_for_its_bytes_and_no_more() {
    let (mut dev, state) = open_16u3();
    // 4000004 bytes in transfers of 229376: 18 of them, 16 in flight.
    set(&mut dev, Key::LimitSamples, Value::U64(2_000_000)).unwrap();
    let packets = capture(&mut dev);
    let log = taken(&state);
    assert!(log.contains(&"stream 82 16x229376".to_owned()));
    // The first two transfers go back in; from the third on those in
    // flight cover the capture, and each one that comes back is the last
    // of its place.
    let depths: Vec<&str> =
        log.iter().map(String::as_str).filter(|l| l.starts_with("depth")).collect();
    let expected: Vec<String> = (0..16).rev().map(|d| format!("depth {d}")).collect();
    assert_eq!(depths, expected);
    let (got, _) = samples(&packets);
    assert_eq!(got.len(), 2_000_000);
    assert_eq!(got[1_999_999], 0x1e_847f & 0xffff);
    assert_eq!(log.last().map(String::as_str), Some("w 0004 0"));
}

#[test]
fn the_narrow_modes_pack_and_send_their_samples() {
    // Eight channels: a byte a sample, 40 MHz over USB 2.
    let (mut dev, state) = open_16u3();
    set(&mut dev, Key::NumLogicChannels, Value::I32(8)).unwrap();
    set(&mut dev, Key::Samplerate, Value::U64(40_000_000)).unwrap();
    set(&mut dev, Key::LimitSamples, Value::U64(300)).unwrap();
    let packets = capture(&mut dev);
    let log = taken(&state);
    assert!(log.contains(&"w 0010 ff".to_owned()) && log.contains(&"w 0014 13".to_owned()));
    assert_eq!(samples(&packets).0, (0..300).map(|i| i & 0xff).collect::<Vec<u32>>());
    assert!(matches!(&packets[0], Packet::Logic(l) if l.unit_size == 1));
    let enabled: Vec<usize> =
        dev.channels().iter().filter(|c| c.enabled).map(|c| c.index).collect();
    assert_eq!(enabled, (0..8).collect::<Vec<usize>>());

    // Four channels: two samples a byte on the wire, a byte each delivered;
    // an odd count takes half of the last byte.
    let (mut dev, state) = open_16u3();
    set(&mut dev, Key::NumLogicChannels, Value::I32(4)).unwrap();
    set(&mut dev, Key::Samplerate, Value::U64(80_000_000)).unwrap();
    set(&mut dev, Key::LimitSamples, Value::U64(1001)).unwrap();
    let packets = capture(&mut dev);
    let log = taken(&state);
    assert!(log.contains(&"w 0010 f".to_owned()) && log.contains(&"w 0014 9".to_owned()));
    assert_eq!(samples(&packets).0, (0..1001).map(|i| i & 0xf).collect::<Vec<u32>>());

    // A 32U3: four bytes a sample, nothing dropped, the second clock base.
    let (mut dev, state) = open(&SLOGIC32U3, Some(Speed::High));
    set(&mut dev, Key::LimitSamples, Value::U64(70_000)).unwrap();
    let packets = capture(&mut dev);
    let log = taken(&state);
    let rate: Vec<&str> =
        writes(&log).into_iter().skip_while(|l| *l != "w 000c 2").take(4).collect();
    // 1400 MHz is at index 0: on to index 1, 800 MHz, and 10 MHz of it.
    assert_eq!(rate, ["w 000c 2", "w 0010 5780001", "w 0010 3200001", "w 0014 4f"]);
    let (got, _) = samples(&packets);
    assert_eq!(got.len(), 70_000);
    assert_eq!(got[69_999], 69_999);
    assert!(matches!(&packets[0], Packet::Logic(l) if l.unit_size == 4));
}

#[test]
fn transfer_size_sets_the_size_of_the_sample_transfers() {
    let (mut dev, state) = open_16u3();
    assert_eq!(dev.get(&TRANSFER_SIZE, None).unwrap(), Value::U64(0));
    // 200k samples are 400004 bytes: two transfers of the driver's own
    // 229376, seven of 65536, which 60000 is rounded up to.
    set(&mut dev, Key::LimitSamples, Value::U64(200_000)).unwrap();
    capture(&mut dev);
    assert!(taken(&state).contains(&"stream 82 2x229376".to_owned()));
    set(&mut dev, TRANSFER_SIZE, Value::U64(60_000)).unwrap();
    assert_eq!(dev.get(&TRANSFER_SIZE, None).unwrap(), Value::U64(60_000));
    state.lock().unwrap().endless = Some(0);
    let packets = capture(&mut dev);
    assert!(taken(&state).contains(&"stream 82 7x65536".to_owned()));
    assert_eq!(samples(&packets).0, (0..200_000).map(|c| c & 0xffff).collect::<Vec<u32>>());
    // No larger than a small capture needs.
    set(&mut dev, TRANSFER_SIZE, Value::U64(64 << 20)).unwrap();
    set(&mut dev, Key::LimitSamples, Value::U64(1000)).unwrap();
    state.lock().unwrap().endless = Some(0);
    capture(&mut dev);
    assert!(taken(&state).contains(&"stream 82 1x32768".to_owned()));
    // 0 is the driver's choice again, and over 128 MiB is refused.
    set(&mut dev, TRANSFER_SIZE, Value::U64(0)).unwrap();
    assert!(set(&mut dev, TRANSFER_SIZE, Value::U64((128 << 20) + 1)).is_err());
    assert!(set(&mut dev, TRANSFER_SIZE, Value::Str("big".into())).is_err());
    assert_eq!(dev.get(&TRANSFER_SIZE, None).unwrap(), Value::U64(0));
    // The key is the last of the options, after the C driver's.
    assert_eq!(dev.options(None).unwrap().last().map(|o| o.key.id()), Some("transfer_size"));
}

#[test]
fn the_mode_follows_the_enabled_channels() {
    let (mut dev, _state) = open_16u3();
    let mode = |dev: &SlogicDevice| dev.get(&Key::NumLogicChannels, None).unwrap();
    // As `-C D0`: every other channel goes, and four are enough.
    for pos in 1..16 {
        dev.enable_channel(pos, false).unwrap();
    }
    assert_eq!(mode(&dev), Value::I32(4));
    // The rate stays, the list grows to the mode's.
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(20_000_000));
    let ValueList::U64(rates) = dev.list(&Key::Samplerate, None).unwrap() else { panic!() };
    assert_eq!(rates.last(), Some(&80_000_000));
    set(&mut dev, Key::Samplerate, Value::U64(80_000_000)).unwrap();
    // D5 needs eight, whose 40 MHz the rate is held to.
    dev.enable_channel(5, true).unwrap();
    assert_eq!(mode(&dev), Value::I32(8));
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(40_000_000));
    dev.enable_channel(9, true).unwrap();
    assert_eq!(mode(&dev), Value::I32(16));
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(20_000_000));
    // With none enabled the mode stays.
    for pos in 0..16 {
        dev.enable_channel(pos, false).unwrap();
    }
    assert_eq!(mode(&dev), Value::I32(16));
    assert!(dev.enable_channel(16, true).is_err());
    // The count as a setting enables exactly its channels.
    set(&mut dev, Key::NumLogicChannels, Value::I32(4)).unwrap();
    assert_eq!(dev.channels().iter().filter(|c| c.enabled).count(), 4);
}

#[test]
fn settings_are_refused_not_bent() {
    let (mut dev, state) = open_16u3();
    // Over the link's rate for the mode, and a rate of no table.
    assert!(set(&mut dev, Key::Samplerate, Value::U64(25_000_000)).is_err());
    assert!(set(&mut dev, Key::Samplerate, Value::U64(1_000_000)).is_err());
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(20_000_000));
    for n in [0, 5, 32, -4] {
        assert!(set(&mut dev, Key::NumLogicChannels, Value::I32(n)).is_err(), "{n}");
    }
    assert!(set(&mut dev, Key::PatternMode, Value::Str("none".into())).is_err());
    set(&mut dev, Key::PatternMode, Value::Str("Emulation".into())).unwrap();
    assert_eq!(dev.get(&Key::PatternMode, None).unwrap(), Value::Str("Emulation".into()));
    assert!(set(&mut dev, Key::CaptureRatio, Value::U64(101)).is_err());
    set(&mut dev, Key::CaptureRatio, Value::U64(100)).unwrap();
    for bad in [(-0.1, 1.0), (1.0, 6.1), (f64::NAN, 1.0)] {
        assert!(set(&mut dev, Key::VoltageThreshold, Value::RangeF64(bad.0, bad.1)).is_err());
    }
    // Two levels are sent as their middle: 1.5 V is 231 counts.
    set(&mut dev, Key::VoltageThreshold, Value::RangeF64(1.0, 2.0)).unwrap();
    set(&mut dev, Key::LimitSamples, Value::U64(10)).unwrap();
    capture(&mut dev);
    let log = taken(&state);
    assert!(log.contains(&"w 0010 e7".to_owned()), "{log:?}");
    // The pattern goes last.
    let w: Vec<&str> = log.iter().map(String::as_str).filter(|l| l.starts_with("w ")).collect();
    assert_eq!(w[w.len() - 4..], ["w 000c 5", "w 0010 2", "w 0004 1", "w 0004 0"]);
    // Nothing of a group, and no key the driver lacks.
    assert!(dev.get(&Key::Samplerate, Some("LA")).is_err());
    assert!(dev.options(Some("LA")).is_err());
    assert!(matches!(dev.options(Some("nope")), Err(Error::ChannelGroup(_))));
    assert!(matches!(dev.get(&Key::Conn, None), Err(Error::UnknownKey(_))));
    assert_eq!(dev.options(None).unwrap().len(), 9);
}

#[test]
fn a_trigger_keeps_the_samples_before_it() {
    let (mut dev, state) = open_16u3();
    set(&mut dev, Key::LimitSamples, Value::U64(1000)).unwrap();
    dev.set_trigger(Some(trigger(&[(1, TriggerMatch::Rising)]))).unwrap();
    let packets = capture(&mut dev);
    // A tenth of the limit comes from before the trigger, which is armed
    // once they are in: D1 rises at 102.
    let (got, at) = samples(&packets);
    assert_eq!(at, Some(100));
    assert_eq!(got.len(), 1000);
    assert_eq!((got[0], got[99], got[100], got[999]), (2, 101, 102, 1001));
    // No end is known ahead: the whole ring, and no transfer taken out.
    let log = taken(&state);
    assert!(log.contains(&"stream 82 16x229376".to_owned()));
    assert!(!log.iter().any(|l| l.starts_with("depth")));

    // No sample from before it: the trigger is the first one delivered.
    set(&mut dev, Key::CaptureRatio, Value::U64(0)).unwrap();
    state.lock().unwrap().endless = Some(0);
    dev.set_trigger(Some(trigger(&[(8, TriggerMatch::Rising)]))).unwrap();
    let (got, at) = samples(&capture(&mut dev));
    assert_eq!((at, got[0], got.len()), (Some(0), 256, 1000));

    // All of them: the trigger comes after the last sample.
    set(&mut dev, Key::CaptureRatio, Value::U64(100)).unwrap();
    state.lock().unwrap().endless = Some(0);
    let (got, at) = samples(&capture(&mut dev));
    assert_eq!((at, got[999], got.len()), (Some(1000), 1279, 1000));
}

#[test]
fn levels_and_edges_all_hold_on_one_sample() {
    let fired = |conditions: &[(usize, TriggerMatch)]| {
        let (mut dev, _state) = open_16u3();
        set(&mut dev, Key::LimitSamples, Value::U64(1000)).unwrap();
        dev.set_trigger(Some(trigger(conditions))).unwrap();
        let (got, at) = samples(&capture(&mut dev));
        got[at.unwrap()]
    };
    assert_eq!(fired(&[(2, TriggerMatch::Falling)]), 104);
    assert_eq!(fired(&[(7, TriggerMatch::Edge)]), 128);
    assert_eq!(
        fired(&[(0, TriggerMatch::One), (1, TriggerMatch::Zero), (2, TriggerMatch::One)]),
        101
    );
    assert_eq!(fired(&[(3, TriggerMatch::Rising), (5, TriggerMatch::One)]), 104);
    // A level that holds already fires on the first sample after those
    // kept, where the C scan waits for a bit of it to change.
    assert_eq!(fired(&[(15, TriggerMatch::Zero)]), 100);
}

#[test]
fn a_trigger_the_analyzer_has_no_form_for_is_refused() {
    let (mut dev, state) = open_16u3();
    set(&mut dev, Key::LimitSamples, Value::U64(100)).unwrap();
    let mut two = trigger(&[(1, TriggerMatch::Rising)]);
    two.stages.push(two.stages[0].clone());
    assert!(matches!(dev.check_capture(Some(&two)), Err(Error::NotSupported(_))));
    dev.set_trigger(Some(two)).unwrap();
    let (tx, _rx) = std::sync::mpsc::sync_channel(16);
    assert!(dev.start(PacketSink::new(tx, 0)).is_err());
    // Nothing was sent.
    assert_eq!(taken(&state), Vec::<String>::new());

    // A channel the mode does not sample. As a setting the count disables
    // it, and a disabled channel's match is left out: the capture has no
    // trigger then.
    set(&mut dev, Key::NumLogicChannels, Value::I32(8)).unwrap();
    let d9 = trigger(&[(9, TriggerMatch::Rising)]);
    assert!(dev.check_capture(Some(&d9)).is_ok());
    dev.set_trigger(Some(d9.clone())).unwrap();
    assert_eq!(samples(&capture(&mut dev)).1, None);
    // Enabled again, it widens the mode, so only a channel list out of
    // step with the mode meets the refusal.
    dev.channels[9].enabled = true;
    assert!(matches!(dev.check_capture(Some(&d9)), Err(Error::Arg(_))));
    assert!(dev.check_capture(None).is_ok());
}

#[test]
fn a_run_that_brings_nothing_is_started_again_once() {
    let (mut dev, state) = open_16u3();
    state.lock().unwrap().swallow = 1;
    set(&mut dev, Key::LimitSamples, Value::U64(1000)).unwrap();
    let packets = capture(&mut dev);
    assert_eq!(samples(&packets).0.len(), 1000);
    assert_eq!(failure(&packets), None);
    let log = taken(&state);
    // Both runs are set up alike, the second after a stop of its own.
    let ctrl: Vec<&str> = log
        .iter()
        .map(String::as_str)
        .filter(|l| l.starts_with("w 0004") || l.starts_with("stream"))
        .collect();
    assert_eq!(
        ctrl,
        [
            "w 0004 0",
            "w 0004 2",
            "w 0004 0",
            "w 0004 0",
            "stream 82 1x32768",
            "w 0004 1",
            "w 0004 0",
            "w 0004 2",
            "w 0004 0",
            "w 0004 0",
            "stream 82 1x32768",
            "w 0004 1",
            "w 0004 0",
        ]
    );

    // Twice: the capture fails, and the analyzer is still told to stop.
    state.lock().unwrap().swallow = 2;
    let packets = capture(&mut dev);
    assert!(failure(&packets).unwrap().contains("also when started again"));
    assert_eq!(samples(&packets).0, Vec::<u32>::new());
    assert_eq!(taken(&state).last().map(String::as_str), Some("w 0004 0"));
}

#[test]
fn samples_that_stop_fail_the_capture() {
    let (mut dev, state) = open_16u3();
    {
        let mut s = state.lock().unwrap();
        s.endless = None;
        s.transfers.push_back(Ok(stream(16, 4, 0, 229_376)));
    }
    set(&mut dev, Key::LimitSamples, Value::U64(200_000)).unwrap();
    let started = Instant::now();
    let packets = capture(&mut dev);
    // What came is delivered, and a second of silence ends it.
    assert_eq!(samples(&packets).0.len(), 114_686);
    assert!(failure(&packets).unwrap().contains("no samples for 1 s"));
    assert!(started.elapsed() >= protocol::STREAM_IDLE);
    assert_eq!(taken(&state).last().map(String::as_str), Some("w 0004 0"));
}

#[test]
fn a_failed_transfer_fails_the_capture() {
    let (mut dev, state) = open_16u3();
    state.lock().unwrap().transfers.push_back(Err(Error::device("stalled")));
    set(&mut dev, Key::LimitSamples, Value::U64(1000)).unwrap();
    let packets = capture(&mut dev);
    assert!(failure(&packets).unwrap().contains("stalled"));
    // The stop still goes out.
    assert_eq!(taken(&state).last().map(String::as_str), Some("w 0004 0"));

    // An analyzer that is gone is not written to.
    state.lock().unwrap().transfers.push_back(Err(Error::Disconnected));
    let packets = capture(&mut dev);
    assert!(failure(&packets).is_some());
    assert_eq!(taken(&state).last().map(String::as_str), Some("w 0004 1"));
}

#[test]
fn a_refused_setting_or_run_starts_no_capture() {
    let start = |refuse: (u16, u32)| {
        let (mut dev, state) = open_16u3();
        state.lock().unwrap().refuse = Some(refuse);
        set(&mut dev, Key::LimitSamples, Value::U64(1000)).unwrap();
        let (tx, _rx) = std::sync::mpsc::sync_channel(16);
        assert!(dev.start(PacketSink::new(tx, 0)).is_err());
        // The device can be started again once it takes the write.
        state.lock().unwrap().refuse = None;
        let log = taken(&state);
        assert_eq!(samples(&capture(&mut dev)).0.len(), 1000);
        log
    };
    // The reset: nothing after it.
    assert_eq!(start((protocol::R_CTRL, protocol::CTRL_RST)), ["w 0004 0", "w 0004 2"]);
    // A mailbox command.
    assert_eq!(start((protocol::R_AUX, protocol::AUX_CMD_RATE)).last().unwrap(), "w 000c 2");
    // The run: the transfers are taken back and the analyzer stopped.
    let log = start((protocol::R_CTRL, protocol::CTRL_RUN));
    assert_eq!(log[log.len() - 3..], ["stream 82 1x32768", "w 0004 1", "w 0004 0"]);
    // The stop is tried twice before the start and is no reason not to
    // go on; the reset's own stop is.
    let log = start((protocol::R_CTRL, protocol::CTRL_STOP));
    assert_eq!(log, ["w 0004 0", "w 0004 0", "w 0004 2", "w 0004 0"]);
}

#[test]
fn the_mailbox_is_asked_until_it_is_ready() {
    let (mut dev, state) = open_16u3();
    state.lock().unwrap().busy = 3;
    set(&mut dev, Key::LimitSamples, Value::U64(1000)).unwrap();
    assert_eq!(samples(&capture(&mut dev)).0.len(), 1000);
    let log = taken(&state);
    assert_eq!(log[5..11], ["w 000c 1", "r 000c", "r 000c", "r 000c", "r 000c", "r 0010"]);
    // Eight reads, and no more.
    state.lock().unwrap().busy = 9;
    let (tx, _rx) = std::sync::mpsc::sync_channel(16);
    assert!(dev.start(PacketSink::new(tx, 0)).is_err());
    let log = taken(&state);
    assert_eq!(log.iter().filter(|l| *l == "r 000c").count(), 8);
    assert_eq!(log.last().map(String::as_str), Some("r 000c"));
}

/// A link on an analyzer with these clock bases.
fn link(bases: &[u16]) -> (Link, Arc<Mutex<State>>) {
    let (t, state) = analyzer(&SLOGIC16U3, None);
    state.lock().unwrap().bases = bases.to_vec();
    (Link::new(t, &SLOGIC16U3), state)
}

#[test]
fn the_clock_base_is_800_mhz_where_there_is_one() {
    let config = |samplerate| Config { channels: 16, samplerate, threshold: 1.7, pattern: 0 };
    let rate = |bases: &[u16], samplerate| {
        let (mut l, state) = link(bases);
        let r = l.configure(&config(samplerate));
        let log = taken(&state);
        let w: Vec<String> = writes(&log)
            .into_iter()
            .skip_while(|l| *l != "w 000c 2")
            .skip(1)
            .take_while(|l| !l.starts_with("w 000c"))
            .map(str::to_owned)
            .collect();
        (r, w)
    };
    // The base at hand: the divider.
    assert_eq!(rate(&[800], 200_000_000).1, ["w 0010 3200000", "w 0014 3"]);
    // 200 MHz is 800 over 4, not 1400 over 7: on to the next index.
    assert_eq!(rate(&[1400, 800], 200_000_000).1, ["w 0010 5780001", "w 0010 3200001", "w 0014 3"]);
    // 1400 MHz, which 800 cannot make, takes the base it divides.
    assert_eq!(rate(&[1400, 800], 1_400_000_000).1, ["w 0010 5780000", "w 0014 0"]);
    // No 800 MHz base: a whole round looking for it (past the index with
    // no base, back to 0), then the first base the rate divides.
    let (r, w) = rate(&[1400], 20_000_000);
    assert!(r.is_ok());
    assert_eq!(w.len(), 10);
    assert_eq!(w[..2], ["w 0010 5780001", "w 0010 0"]);
    assert_eq!(w[8..], ["w 0010 5780000", "w 0014 45"]);
    // And none that it divides: libslogic's plain error.
    let (r, w) = rate(&[1400], 16_000_000);
    assert!(matches!(r, Err(Fail::NoBase(16_000_000))));
    assert_eq!(w.len(), 16);
    assert_eq!(Fail::NoBase(1).code(), -1);
    assert_eq!(Fail::Timeout.code(), -4);
    assert_eq!(Fail::Io(Error::Timeout).code(), -3);
    assert_eq!(Fail::Arg("").code(), -2);
    assert!(matches!(link(&[800]).0.configure(&config(0)), Err(Fail::Arg(_))));
}

#[test]
fn transfers_are_sized_as_the_c_drivers() {
    // 5 ms of samples in multiples of 32 KiB, no more than the capture.
    assert_eq!(protocol::pick_size(40_000_000, 0), 229_376);
    assert_eq!(protocol::pick_size(40_000_000, 2004), 32_768);
    assert_eq!(protocol::pick_size(40_000_000, 400_004), 229_376);
    assert_eq!(protocol::pick_size(10_000_000, 0), 65_536);
    assert_eq!(protocol::pick_size(400_000_000, 0), 2_031_616);
    assert_eq!(protocol::pick_size(800_000_000, 0), 2_097_152);
    assert_eq!(protocol::pick_size(1000, 0), 32_768);
    assert_eq!(protocol::pick_size(1000, 40_000), 32_768);
    // As many as cover the capture, 16 at most, and 8 MiB in flight but
    // for the four the analyzer needs.
    let linux = 8 << 20;
    assert_eq!(protocol::ring(2004, 32_768, linux), 1);
    assert_eq!(protocol::ring(400_004, 229_376, linux), 2);
    assert_eq!(protocol::ring(4_000_004, 229_376, linux), 16);
    assert_eq!(protocol::ring(0, 229_376, linux), 16);
    assert_eq!(protocol::ring(0, 1_048_576, linux), 8);
    assert_eq!(protocol::ring(0, 2_031_616, linux), 4);
    assert_eq!(protocol::ring(3_000_000, 2_031_616, linux), 2);
    // 256 MiB elsewhere: the C driver's 16 for every size it picks, and
    // as many as fit of a size asked for, four at least.
    let other = 256 << 20;
    assert_eq!(protocol::ring(0, 2_031_616, other), 16);
    assert_eq!(protocol::ring(3_000_000, 2_031_616, other), 2);
    assert_eq!(protocol::ring(0, 32 << 20, other), 8);
    assert_eq!(protocol::ring(0, 64 << 20, other), 4);
    assert_eq!(protocol::ring(0, 128 << 20, other), 4);
    // A size asked for: a multiple of 32 KiB, no more than the capture.
    assert_eq!(protocol::fixed_size(0, 0), None);
    assert_eq!(protocol::fixed_size(1, 0), Some(32_768));
    assert_eq!(protocol::fixed_size(64_000_000, 0), Some(64_028_672));
    assert_eq!(protocol::fixed_size(64 << 20, 2004), Some(32_768));
    assert_eq!(protocol::fixed_size(65_536, 400_004), Some(65_536));
    assert_eq!(protocol::fixed_size(128 << 20, 0), Some(128 << 20));
    assert_eq!(protocol::fixed_size((128 << 20) + 1, 0), None);
    assert_eq!(protocol::duration_ms(32_768, 40_000_000), 1);
    assert_eq!(protocol::duration_ms(229_376, 40_000_000), 5);
    assert_eq!(protocol::xfer_timeout(1, 0), Duration::from_millis(50));
    assert_eq!(protocol::xfer_timeout(5, 15), Duration::from_millis(110));
    assert_eq!(protocol::bytes_for_samples(4, 1001), 501);
    assert_eq!(protocol::bytes_for_samples(16, 1000), 2000);
    // A limit that stands for "forever" does not wrap to a short capture.
    assert_eq!(protocol::bytes_for_samples(4, 1 << 62), 1 << 61);
    assert_eq!(protocol::bytes_for_samples(16, u64::MAX), u64::MAX);
    assert_eq!(protocol::unit_size(4), 1);
    assert_eq!(protocol::unit_size(32), 4);
    // 1.7 V, 0 and the 6 V a threshold is held to.
    assert_eq!(protocol::vth_to_dac(DEFAULT_THRESHOLD), 261);
    assert_eq!(protocol::vth_to_dac(-1.0), 0);
    assert_eq!(protocol::vth_to_dac(9.0), 923);
}

/// Feeds `pieces` and gives the samples delivered with the trigger's
/// place.
fn fed(acc: &mut Acc, pieces: &[&[u8]]) -> (Vec<u32>, Option<usize>, bool) {
    let unit = acc.unit();
    let mut got = Vec::new();
    let mut at = None;
    let mut done = false;
    for p in pieces {
        done = acc.feed(p, &mut |o| match o {
            Out::Samples(s) => {
                got.extend(
                    s.chunks(unit).map(|c| c.iter().rev().fold(0, |v, b| v << 8 | u32::from(*b))),
                );
            }
            Out::Trigger => at = Some(got.len()),
        });
    }
    (got, at, done)
}

#[test]
fn a_sample_cut_by_a_transfers_end_is_put_together() {
    // Two bytes a sample, cut after an odd count of bytes, with the four
    // dropped bytes cut as well.
    let wire = stream(16, 4, 0, 44);
    let mut acc = Acc::new(16, 0, None, 0, 4);
    let (got, _, done) = fed(&mut acc, &[&wire[..3], &wire[3..9], &wire[9..10], &wire[10..]]);
    assert_eq!(got, (0..20).collect::<Vec<u32>>());
    assert!(!done);
    assert_eq!(acc.delivered(), 20);
    // Four bytes a sample, a byte at a time.
    let wire = stream(32, 0, 4 * 70_000, 12);
    let mut acc = Acc::new(32, 2, None, 0, 0);
    let pieces: Vec<&[u8]> = wire.chunks(1).collect();
    let (got, _, done) = fed(&mut acc, &pieces);
    assert_eq!(got, [70_000, 70_001]);
    assert!(done);
    // A run started again forgets the half sample and drops anew.
    let mut acc = Acc::new(16, 0, None, 0, 4);
    fed(&mut acc, &[&stream(16, 4, 0, 7)]);
    acc.rearm();
    assert_eq!(fed(&mut acc, &[&stream(16, 4, 0, 8)]).0, [0, 1]);
}

#[test]
fn the_samples_before_a_trigger_are_the_last_ones() {
    // Eight channels, 5 kept: the counter's bit 4 rises at 16, 48, ...
    let wire = stream(8, 0, 0, 64);
    let mut spec = TriggerSpec::default();
    assert!(spec.add(4, TriggerMatch::Rising));
    let mut acc = Acc::new(8, 12, Some(spec), 5, 0);
    assert!(acc.has_trigger() && !acc.triggered());
    let (got, at, done) = fed(&mut acc, &[&wire[..3], &wire[3..7], &wire[7..]]);
    assert_eq!((at, done), (Some(5), true));
    assert_eq!(got, (11..23).collect::<Vec<u32>>());
    assert_eq!(acc.trigger_index(), 5);
    // An edge from the last sample kept counts: 16 kept, bit 4 rises on
    // the next one.
    let mut acc = Acc::new(8, 20, Some(spec), 16, 0);
    let (got, at, _) = fed(&mut acc, &[&wire]);
    assert_eq!((at, got[0], got[16]), (Some(16), 0, 16));
    // The first sample of a capture meets levels, not edges.
    let mut level = TriggerSpec::default();
    level.add(0, TriggerMatch::Zero);
    assert_eq!(fed(&mut Acc::new(8, 4, Some(level), 0, 0), &[&wire]).1, Some(0));
    let mut edge = TriggerSpec::default();
    edge.add(0, TriggerMatch::Edge);
    let (got, at, _) = fed(&mut Acc::new(8, 4, Some(edge), 0, 0), &[&wire]);
    assert_eq!((at, got[0]), (Some(0), 1));
    // More kept than the limit is the limit; a spec of nothing is no
    // trigger; a match with no form here is refused.
    let mut acc = Acc::new(8, 4, Some(spec), 100, 0);
    let (got, at, done) = fed(&mut acc, &[&wire]);
    assert_eq!((got, at, done), (vec![12, 13, 14, 15], Some(4), true));
    assert!(!Acc::new(8, 4, Some(TriggerSpec::default()), 2, 0).has_trigger());
    assert!(!TriggerSpec::default().add(0, TriggerMatch::Over));
    assert!(!TriggerSpec::default().add(32, TriggerMatch::One));
    // Four channels, two samples a byte: bit 3 falls at 16.
    let wire = stream(4, 0, 0, 16);
    let mut fall = TriggerSpec::default();
    fall.add(3, TriggerMatch::Falling);
    let (got, at, _) = fed(&mut Acc::new(4, 8, Some(fall), 3, 0), &[&wire[..5], &wire[5..]]);
    assert_eq!((at, got), (Some(3), vec![13, 14, 15, 0, 1, 2, 3, 4]));
}

#[test]
fn the_report_is_libslogics_line() {
    let config = Config { channels: 16, samplerate: 20_000_000, threshold: 1.7, pattern: 0 };
    let mut report = Report {
        model: &SLOGIC16U3,
        config,
        end: End::Error("stall"),
        samples: 0,
        limit: 1000,
        fit: RateFit::default(),
        size: 32_768,
        ring: 1,
        rearms: 1,
        trigger: None,
        backlog_peak: 0,
    };
    // The line of the emulator's golden, `two-runs-swallowed.out`.
    assert_eq!(
        report.line(),
        "slogic-report v1 model=SLogic16U3 ch=16 rate_mhz=20 end=error:stall samples=0/1000 \
         bytes=0 mbps=nan exp_mbps=40.0 fit_n=0 span_ms=0.0 cold_ms=nan xfer=32768x1 rearms=1 \
         trig=none q_peak_mb=0.0"
    );
    // 40 MB/s that began 2 ms after the run: 200 kB every 5 ms.
    let mut fit = RateFit::default();
    for i in 1..=4u64 {
        fit.add((2000 + 5000 * i) as f64, 200_000);
    }
    let (mbps, cold) = fit.get().unwrap();
    assert!((mbps - 40.0).abs() < 1e-9 && (cold - 2.0).abs() < 1e-9, "{mbps} {cold}");
    assert_eq!((fit.count(), fit.bytes(), fit.span_ms()), (4, 800_000, 15.0));
    report.fit = fit;
    report.end = End::Ok;
    report.samples = 1000;
    report.trigger = Some(100);
    report.config.samplerate = 12_500_000;
    assert!(report.line().contains(
        "rate_mhz=12.5 end=ok samples=1000/1000 bytes=800000 mbps=40.0 exp_mbps=25.0 fit_n=4 \
         span_ms=15.0 cold_ms=2.0"
    ));
    report.backlog_peak = 6_100_000;
    assert!(report.line().ends_with("trig=at:100,pre:100 q_peak_mb=6.1"));
    // One transfer is no rate.
    let mut one = RateFit::default();
    one.add(10.0, 5);
    one.add(20.0, 0);
    assert!(one.get().is_none());
}

#[test]
fn samples_that_come_faster_than_they_are_taken_fail_the_capture() {
    // The analyzer cannot wait, so its transfers are taken whoever reads
    // the packets; here nobody does for a while, and what waits passes the
    // bound (8 MiB under test).
    let (mut dev, state) = open_16u3();
    let (tx, rx) = std::sync::mpsc::sync_channel(2);
    dev.start(PacketSink::new(tx, 0)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while state.lock().unwrap().running && Instant::now() < deadline {
        std::thread::yield_now();
    }
    // The analyzer was stopped with nobody having read a packet.
    assert!(!state.lock().unwrap().running);
    let packets = until_end(&rx);
    assert!(failure(&packets).unwrap().contains("faster than they are taken"));
    dev.stop().unwrap();
    assert_eq!(taken(&state).last().map(String::as_str), Some("w 0004 0"));
    // A capture smaller than the bound cannot fail for it.
    set(&mut dev, Key::LimitSamples, Value::U64(2_000_000)).unwrap();
    state.lock().unwrap().endless = Some(0);
    let packets = capture(&mut dev);
    assert_eq!(failure(&packets), None);
    assert_eq!(samples(&packets).0.len(), 2_000_000);
}

#[test]
fn continuous_runs_past_the_limit_until_a_limit_is_set() {
    let (mut dev, state) = open_16u3();
    let continuous = |dev: &SlogicDevice| dev.get(&Key::Continuous, None).unwrap();
    // No limit yet: a capture would not end.
    assert_eq!(continuous(&dev), Value::Bool(true));
    set(&mut dev, Key::LimitSamples, Value::U64(10)).unwrap();
    assert_eq!(continuous(&dev), Value::Bool(false));
    // Continuous: the limit waits, and the capture runs until the stop.
    set(&mut dev, Key::Continuous, Value::Bool(true)).unwrap();
    assert_eq!(continuous(&dev), Value::Bool(true));
    assert_eq!(dev.get(&Key::LimitSamples, None).unwrap(), Value::U64(10));
    let (tx, rx) = std::sync::mpsc::sync_channel(1 << 16);
    dev.start(PacketSink::new(tx, 0)).unwrap();
    let mut seen = 0;
    while seen < 100 {
        match rx.recv_timeout(Duration::from_secs(20)).unwrap().1 {
            Packet::Logic(l) => seen += l.data.len() / l.unit_size,
            Packet::End | Packet::Failed(_) => panic!("the capture ended at {seen} samples"),
            _ => {}
        }
    }
    dev.stop().unwrap();
    // Off, the limit holds again; and a limit set ends it too.
    set(&mut dev, Key::Continuous, Value::Bool(false)).unwrap();
    state.lock().unwrap().endless = Some(0);
    assert_eq!(samples(&capture(&mut dev)).0.len(), 10);
    set(&mut dev, Key::Continuous, Value::Bool(true)).unwrap();
    set(&mut dev, Key::LimitSamples, Value::U64(20)).unwrap();
    assert_eq!(continuous(&dev), Value::Bool(false));
    state.lock().unwrap().endless = Some(0);
    assert_eq!(samples(&capture(&mut dev)).0.len(), 20);
    assert!(set(&mut dev, Key::Continuous, Value::U64(1)).is_err());
}

#[test]
fn a_limit_that_stands_for_forever_is_not_a_short_capture() {
    // 2^62 samples of 4 channels are 2^64 bits: the count of their bytes
    // once wrapped to none, and the capture ended after one transfer.
    let (mut dev, _state) = open_16u3();
    set(&mut dev, Key::NumLogicChannels, Value::I32(4)).unwrap();
    set(&mut dev, Key::LimitSamples, Value::U64(1 << 62)).unwrap();
    let (tx, rx) = std::sync::mpsc::sync_channel(1 << 16);
    dev.start(PacketSink::new(tx, 0)).unwrap();
    let mut seen = 0;
    while seen < 200_000 {
        match rx.recv_timeout(Duration::from_secs(20)).unwrap().1 {
            Packet::Logic(l) => seen += l.data.len() / l.unit_size,
            Packet::End | Packet::Failed(_) => panic!("the capture ended at {seen} samples"),
            _ => {}
        }
    }
    dev.stop().unwrap();
}

#[test]
fn a_stop_ends_a_capture_with_no_limit() {
    let (mut dev, state) = open_16u3();
    let (tx, rx) = std::sync::mpsc::sync_channel(1 << 16);
    dev.start(PacketSink::new(tx, 0)).unwrap();
    // Some samples, then the stop.
    let mut seen = 0;
    while seen < 3 {
        if let (_, Packet::Logic(_)) = rx.recv_timeout(Duration::from_secs(20)).unwrap() {
            seen += 1;
        }
    }
    dev.stop().unwrap();
    assert_eq!(taken(&state).last().map(String::as_str), Some("w 0004 0"));
    // The link is back: the next capture starts.
    set(&mut dev, Key::LimitSamples, Value::U64(10)).unwrap();
    state.lock().unwrap().endless = Some(0);
    assert_eq!(samples(&capture(&mut dev)).0.len(), 10);
    assert!(matches!(dev.start(PacketSink::new(std::sync::mpsc::sync_channel(1).0, 0)), Ok(())));
    assert!(matches!(
        dev.start(PacketSink::new(std::sync::mpsc::sync_channel(1).0, 0)),
        Err(Error::Busy)
    ));
    dev.close().unwrap();
}

#[test]
fn a_close_does_not_wait_on_a_queue_nobody_reads() {
    let (dev, _state) = open_16u3();
    // No limit: the samples come on, and the queue of one packet is full.
    crate::core::device::close_with_an_unread_queue(
        Box::new(dev),
        Duration::from_millis(100),
        Duration::from_secs(30),
    );
}
