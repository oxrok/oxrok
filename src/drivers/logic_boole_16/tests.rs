//! Tests of the driver against a board made of a few lines: what it
//! sends, in which order, and what it makes of the words.

use super::*;
use crate::usb::ControlRequest;
use std::collections::VecDeque;
use std::sync::mpsc::Receiver;

/// What the board is and does, shared with the test.
#[allow(clippy::struct_excessive_bools)]
struct BoardState {
    /// Every transfer, as a line.
    log: Vec<String>,
    product: &'static str,
    fw_version: u16,
    /// What `BB` answers; `None` for a firmware that stalls it.
    mark: Option<u8>,
    /// The FPGA holds a design: DONE is high and the registers answer.
    configured: bool,
    /// The design version a loaded bitstream gives.
    loads_version: u8,
    /// Bitstream bytes of the load under way, or of the last one.
    cfg_bytes: u32,
    cfg_flags: u16,
    regs: [u8; 256],
    /// Status flags `STREAM` and `RUN`.
    flags: u8,
    /// Status polls after RUN rose until the FPGA says done; `None`: never.
    done_after: Option<usize>,
    polls: usize,
    /// What the stream gives, in order; then silence.
    transfers: VecDeque<Result<Vec<u8>>>,
    /// What the FX3's memory holds, by address, and where it was started.
    memory: Vec<(u32, Vec<u8>)>,
    entry: Option<u32>,
    /// A read back from the boot loader gives other bytes.
    corrupts: bool,
    /// Interface 0 is claimed through one of the board's handles.
    claimed: bool,
    /// The reads cannot be queued.
    no_stream: bool,
}

impl Default for BoardState {
    fn default() -> Self {
        let mut regs = [0u8; 256];
        regs[..3].copy_from_slice(&protocol::DESIGN_ID);
        regs[protocol::REG_VERSION] = 5;
        regs[protocol::REG_STATUS] = protocol::ST_LOCKED;
        regs[protocol::REG_THRESHOLDS + 1] = 8;
        regs[protocol::REG_THRESHOLDS + 3] = 8;
        regs[protocol::REG_FIFO_BITS] = 13;
        regs[protocol::REG_FASTEST] = 200;
        regs[protocol::REG_STAGES] = 4;
        BoardState {
            log: Vec::new(),
            product: protocol::PRODUCT,
            fw_version: 3,
            mark: Some(1),
            configured: true,
            loads_version: 5,
            cfg_bytes: 0,
            cfg_flags: 0,
            regs,
            flags: 0,
            done_after: Some(1),
            polls: 0,
            transfers: VecDeque::new(),
            memory: Vec::new(),
            entry: None,
            corrupts: false,
            claimed: false,
            no_stream: false,
        }
    }
}

/// One open handle of the board, or of the FX3's boot loader.
struct Board {
    info: UsbDeviceInfo,
    state: Arc<Mutex<BoardState>>,
    holds: bool,
}

type Shared = Arc<Mutex<BoardState>>;

fn info(id: UsbId, address: u8) -> UsbDeviceInfo {
    UsbDeviceInfo {
        vendor_id: id.vendor,
        product_id: id.product,
        bus: 3,
        address,
        ports: vec![1, 4],
        ..UsbDeviceInfo::default()
    }
}

fn board() -> (Box<dyn Transport>, Shared) {
    let state = Arc::new(Mutex::new(BoardState::default()));
    (handle(&info(ID, 9), &state), state)
}

fn handle(info: &UsbDeviceInfo, state: &Shared) -> Box<dyn Transport> {
    Box::new(Board { info: info.clone(), state: Arc::clone(state), holds: false })
}

fn taken(state: &Shared) -> Vec<String> {
    std::mem::take(&mut state.lock().unwrap().log)
}

fn string(text: &str) -> Vec<u8> {
    let mut d = vec![2 + 2 * text.len() as u8, 3];
    d.extend(text.bytes().flat_map(|b| [b, 0]));
    d
}

impl Drop for Board {
    fn drop(&mut self) {
        if self.holds {
            self.state.lock().unwrap().claimed = false;
        }
    }
}

impl BoardState {
    fn status(&self) -> Vec<u8> {
        let mut raw = vec![0u8; 64];
        raw[..4].copy_from_slice(b"LBC2");
        raw[4..6].copy_from_slice(&self.fw_version.to_le_bytes());
        raw[7] = self.flags;
        raw[32..36].copy_from_slice(&self.cfg_bytes.to_le_bytes());
        raw[36..38].copy_from_slice(&self.cfg_flags.to_le_bytes());
        if self.configured {
            raw[7] |= protocol::FLAG_FPGA_ANSWERS;
            raw[27] = 0x08;
            raw[62] = self.regs[protocol::REG_VERSION];
            raw[63] = self.regs[protocol::REG_STATUS];
        }
        raw
    }
}

impl Transport for Board {
    fn info(&self) -> &UsbDeviceInfo {
        &self.info
    }
    fn set_configuration(&mut self, _configuration: u8) -> Result<()> {
        Ok(())
    }
    fn string_indexes(&mut self) -> Result<[u8; 3]> {
        Ok([1, 2, 3])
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
        Ok(1024)
    }
    fn interfaces(&mut self) -> Result<Vec<crate::usb::InterfaceDesc>> {
        Ok(Vec::new())
    }
    fn control_out(&mut self, r: ControlRequest, d: &[u8], _t: Duration) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        assert_eq!((r.request_type, r.index & 0xff00), (0x40, r.index & 0xff00));
        if self.info.id() == BOOT_ID {
            assert_eq!(r.request, protocol::REQ_BOOT_MEMORY);
            let address = u32::from(r.value) | u32::from(r.index) << 16;
            if d.is_empty() {
                s.log.push(format!("jump {address:08x}"));
                s.entry = Some(address);
                return Err(Error::Disconnected);
            }
            assert!(d.len() <= 4096);
            s.log.push(format!("write {address:08x} {}", d.len()));
            s.memory.push((address, d.to_vec()));
            return Ok(());
        }
        match r.request {
            protocol::REQ_FPGA_BEGIN => {
                s.log.push("fpga begin".into());
                s.configured = false;
                s.cfg_bytes = 0;
                s.cfg_flags = protocol::CFG_READY;
            }
            protocol::REQ_FPGA_DATA => {
                assert!(!d.is_empty() && d.len() <= 4096);
                s.log.push(format!("fpga data {}", d.len()));
                s.cfg_bytes += d.len() as u32;
            }
            protocol::REQ_FPGA_END => {
                s.log.push("fpga end".into());
                s.cfg_flags |= protocol::CFG_DONE;
                s.configured = true;
                s.regs[protocol::REG_VERSION] = s.loads_version;
            }
            protocol::REQ_REG_WRITE => {
                let at = usize::from(r.value);
                let hex: Vec<String> = d.iter().map(|b| format!("{b:02x}")).collect();
                s.log.push(format!("w {at:02x} {}", hex.join("")));
                s.regs[at..at + d.len()].copy_from_slice(d);
            }
            protocol::REQ_PORT_START => s.log.push("port start".into()),
            protocol::REQ_STREAM_START => {
                s.log.push(format!("stream start {} {}", r.value, r.index));
                s.flags |= protocol::FLAG_STREAM;
            }
            protocol::REQ_STREAM_STOP => {
                s.log.push("stream stop".into());
                s.flags &= !(protocol::FLAG_STREAM | protocol::FLAG_RUN);
            }
            protocol::REQ_RUN => {
                s.log.push(format!("run {}", r.value));
                if r.value == 1 {
                    s.flags |= protocol::FLAG_RUN;
                    s.polls = 0;
                    s.regs[protocol::REG_STATUS] &= !protocol::ST_DONE;
                } else {
                    s.flags &= !protocol::FLAG_RUN;
                }
            }
            // The end of the data: an empty packet.
            protocol::REQ_STREAM_END => {
                s.log.push("stream end".into());
                s.transfers.push_back(Ok(Vec::new()));
            }
            other => panic!("request {other:02x} out"),
        }
        Ok(())
    }
    fn control_in(&mut self, r: ControlRequest, len: usize, _t: Duration) -> Result<Vec<u8>> {
        let mut s = self.state.lock().unwrap();
        if r.request_type == 0 {
            s.log.push(format!("string {:#06x}", r.value));
            return match r.value {
                0x0300 => Ok(vec![4, 3, 0x09, 0x04]),
                0x0301 => Ok(string(protocol::MANUFACTURER)),
                0x0302 => Ok(string(s.product)),
                0x0303 => Ok(string("0123456789ABCDEF")),
                _ => Err(Error::device("stalled")),
            };
        }
        if self.info.id() == BOOT_ID {
            assert_eq!(r.request, protocol::REQ_BOOT_MEMORY);
            let address = u32::from(r.value) | u32::from(r.index) << 16;
            let (_, data) = s.memory.iter().rev().find(|(a, _)| *a == address).expect("written");
            assert_eq!(data.len(), len);
            let mut data = data.clone();
            if s.corrupts {
                data[0] ^= 1;
            }
            return Ok(data);
        }
        match r.request {
            protocol::REQ_STATUS => {
                assert_eq!(len, 64);
                if s.flags & protocol::FLAG_RUN != 0 {
                    s.polls += 1;
                    if s.done_after.is_some_and(|n| s.polls >= n) {
                        s.regs[protocol::REG_STATUS] |= protocol::ST_DONE;
                    }
                }
                s.log.push("status".into());
                Ok(s.status())
            }
            protocol::REQ_MARK => {
                s.log.push("mark".into());
                s.mark.map(|m| vec![m, 0, 0, 0]).ok_or_else(|| Error::device("stalled"))
            }
            protocol::REQ_REG_READ => {
                let at = usize::from(r.value);
                s.log.push(format!("r {at:02x} {len}"));
                if !s.configured {
                    return Err(Error::device("stalled"));
                }
                Ok(s.regs[at..at + len].to_vec())
            }
            other => panic!("request {other:02x} in"),
        }
    }
    fn bulk_out(&mut self, _e: u8, data: &[u8], _t: Duration) -> Result<usize> {
        Ok(data.len())
    }
    fn bulk_in(&mut self, _e: u8, _l: usize, _t: Duration) -> Result<Vec<u8>> {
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
        let mut s = self.state.lock().unwrap();
        s.log.push(format!("stream {endpoint:02x} {depth}x{size}"));
        if s.no_stream {
            return Err(Error::Disconnected);
        }
        Ok(Box::new(Words(Arc::clone(&self.state))))
    }
}

struct Words(Shared);

impl BulkStream for Words {
    fn next(&mut self, timeout: Duration) -> Result<Vec<u8>> {
        let next = self.0.lock().unwrap().transfers.pop_front();
        next.unwrap_or_else(|| {
            std::thread::sleep(timeout.min(Duration::from_millis(1)));
            Err(Error::Timeout)
        })
    }
}

/// A bitstream's stand-in: the sync word, then nothing of note.
#[allow(clippy::unnecessary_wraps)]
fn firmware(name: &str) -> Result<Vec<u8>> {
    if name == protocol::BITSTREAM {
        let mut bits = vec![0xff; 16];
        bits.extend_from_slice(&[0xaa, 0x99, 0x55, 0x66]);
        bits.resize(5000, 0x5a);
        return Ok(bits);
    }
    // Two sections, the first of more than one request.
    let mut img = b"CY\x1c\xb0".to_vec();
    let mut sum = 0u32;
    for (address, len) in [(0x4000_3000u32, 5000usize), (0x100, 8)] {
        img.extend_from_slice(&(len as u32 / 4).to_le_bytes());
        img.extend_from_slice(&address.to_le_bytes());
        for i in 0..len / 4 {
            let word = address.wrapping_add(i as u32);
            sum = sum.wrapping_add(word);
            img.extend_from_slice(&word.to_le_bytes());
        }
    }
    img.extend_from_slice(&[0; 4]);
    img.extend_from_slice(&0x4000_3000u32.to_le_bytes());
    img.extend_from_slice(&sum.to_le_bytes());
    Ok(img)
}

#[allow(clippy::unnecessary_wraps)]
fn bad_firmware(name: &str) -> Result<Vec<u8>> {
    let mut img = firmware(name)?;
    img[20] ^= 0x10;
    Ok(img)
}

fn no_pause(_: Duration) {}

/// A scan of `present`, where `after` is what the bus lists once a board
/// was given its firmware.
fn scan(
    present: &[UsbDeviceInfo],
    after: &[UsbDeviceInfo],
    load: bool,
    reader: FirmwareReader,
    state: &Shared,
) -> Vec<Box<dyn Device>> {
    let mut host = Host {
        open: &mut |d| Ok(handle(d, state)),
        list: &mut || after.to_vec(),
        firmware: reader,
        revision: None,
        pause: no_pause,
    };
    scan_on(None, present, load, &mut host)
}

fn device(state: &Shared, named: Option<&str>) -> Result<LogicBoole16Device> {
    let mut t = handle(&info(ID, 9), state);
    let mut dev = LogicBoole16Device::probe(t.as_mut(), firmware, named)?;
    dev.pending = Some(t);
    Ok(dev)
}

/// An open board whose FPGA runs its design.
fn open_board() -> (LogicBoole16Device, Shared) {
    let (t, state) = board();
    drop(t);
    let mut dev = device(&state, None).unwrap();
    dev.open().unwrap();
    taken(&state);
    (dev, state)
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

/// Runs a capture to its end and gives its packets, the header left out.
fn capture(dev: &mut LogicBoole16Device) -> Vec<Packet> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1024);
    dev.start(PacketSink::new(tx, 0)).unwrap();
    let packets = until_end(&rx);
    dev.stop().unwrap();
    packets
}

fn word(sample: u16, more: u16) -> Vec<u8> {
    let mut w = sample.to_le_bytes().to_vec();
    w.extend_from_slice(&more.to_le_bytes());
    w
}

fn logic(values: &[u16]) -> Packet {
    Packet::logic(2, values.iter().flat_map(|v| v.to_le_bytes()).collect())
}

fn stage(conditions: &[(usize, TriggerMatch)]) -> crate::core::trigger::TriggerStage {
    crate::core::trigger::TriggerStage {
        conditions: conditions
            .iter()
            .map(|(channel, matches)| crate::core::trigger::TriggerCondition {
                channel: *channel,
                matches: *matches,
                value: 0.0,
            })
            .collect(),
        ..Default::default()
    }
}

fn trigger(stages: Vec<crate::core::trigger::TriggerStage>) -> Trigger {
    Trigger { stages, ..Trigger::default() }
}

const PROBE: [&str; 8] = [
    "string 0x0300",
    "string 0x0301",
    "string 0x0300",
    "string 0x0302",
    "status",
    "mark",
    "string 0x0300",
    "string 0x0303",
];

#[test]
fn the_scan_reads_strings_status_and_mark_and_claims_nothing() {
    let (t, state) = board();
    drop(t);
    let dev = device(&state, None).unwrap();
    assert_eq!(taken(&state), PROBE);
    assert!(!state.lock().unwrap().claimed);
    let i = dev.info();
    assert_eq!(
        (i.vendor.as_str(), i.model.as_str(), i.version.as_str(), i.serial.as_str()),
        ("Near Field Supply", "Logic Boole 16", "V1.0.1", "0123456789ABCDEF")
    );
    assert_eq!(i.conn.as_deref(), Some("3.9"));
    let names: Vec<&str> = dev.channels().iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names[..2], ["A0", "A1"]);
    assert_eq!(names[7..10], ["A7", "B0", "B1"]);
    assert_eq!(names.len(), 16);
    let groups: Vec<_> =
        dev.channel_groups().iter().map(|g| (g.name.as_str(), g.channels.clone())).collect();
    assert_eq!(groups, [("A", (0..8).collect::<Vec<_>>()), ("B", (8..16).collect())]);
}

/// A frontend keeps the devices a scan gave while it scans again: the
/// second scan must find the board too, and keep nothing of it either.
#[test]
fn a_rescan_while_a_scanned_device_lives_finds_the_board_again() {
    let (t, state) = board();
    drop(t);
    let present = [info(ID, 9)];
    let first = scan(&present, &[], true, firmware, &state);
    assert_eq!(first.len(), 1);
    assert!(!state.lock().unwrap().claimed, "the scan left the board claimed");
    assert_eq!(Arc::strong_count(&state), 1, "the scanned device holds a handle of the board");
    assert_eq!(taken(&state), PROBE);
    let second = scan(&present, &[], true, firmware, &state);
    assert_eq!(second.len(), 1, "a rescan with the first device alive lost the board");
    assert_eq!(first[0].info().serial, second[0].info().serial);
    assert_eq!(Arc::strong_count(&state), 1);
    // While one is open, a scan still lists the board.
    let mut opened = device(&state, None).unwrap();
    opened.open().unwrap();
    assert!(state.lock().unwrap().claimed);
    assert_eq!(scan(&present, &[], false, firmware, &state).len(), 1);
    opened.close().unwrap();
    assert!(!state.lock().unwrap().claimed, "the close left the board claimed");
}

#[test]
fn another_device_with_the_sdk_examples_ids_is_left_alone() {
    let (t, state) = board();
    drop(t);
    state.lock().unwrap().product = "FX3 Bulk Loop";
    assert!(scan(&[info(ID, 9)], &[], true, firmware, &state).is_empty());
    // Its two strings are read and nothing else.
    assert_eq!(taken(&state), PROBE[..4]);
    let other = info(UsbId { vendor: 0x04b4, product: 0x00f0 }, 9);
    assert!(scan(&[other], &[], true, firmware, &state).is_empty());
    assert_eq!(taken(&state), Vec::<String>::new());
}

#[test]
fn firmware_older_than_3_is_no_device() {
    let (t, state) = board();
    drop(t);
    state.lock().unwrap().fw_version = 2;
    assert!(device(&state, None).is_err());
    assert_eq!(taken(&state), PROBE[..5]);
}

#[test]
fn the_revision_is_the_one_named_or_the_boards_mark() {
    let (t, state) = board();
    drop(t);
    // Named: the board is not asked.
    let dev = device(&state, Some("1.0.0")).unwrap();
    assert_eq!(dev.info().version, "V1.0.0");
    assert!(!taken(&state).contains(&"mark".to_owned()));
    // A name of no revision, and an empty one: the mark.
    for name in ["3.0", ""] {
        let dev = device(&state, Some(name)).unwrap();
        assert_eq!(dev.info().version, "V1.0.1");
        assert!(taken(&state).contains(&"mark".to_owned()));
    }
    // No mark, or one of no revision: the first board.
    for mark in [None, Some(0xff)] {
        state.lock().unwrap().mark = mark;
        assert_eq!(device(&state, None).unwrap().info().version, "V1.0.0");
    }
}

#[test]
fn a_scan_of_every_driver_leaves_a_boot_loader_alone() {
    let state = Arc::new(Mutex::new(BoardState::default()));
    let found = scan(&[info(BOOT_ID, 5)], &[info(ID, 9)], false, firmware, &state);
    assert!(found.is_empty());
    assert_eq!(taken(&state), Vec::<String>::new(), "the FX3 was opened or written to");
}

#[test]
fn a_named_scan_loads_the_firmware_and_takes_the_board_that_returns() {
    let state = Arc::new(Mutex::new(BoardState::default()));
    // Another board runs already, at address 7: it is not the one that
    // returns.
    let present = [info(ID, 7), info(BOOT_ID, 5)];
    let after = [info(ID, 7), info(ID, 9)];
    let found = scan(&present, &after, true, firmware, &state);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].info().conn.as_deref(), Some("3.7"));
    assert_eq!(found[1].info().conn.as_deref(), Some("3.9"));
    let log = taken(&state);
    assert_eq!(log[..8], PROBE);
    // Each part written is read back; then the jump to the entry.
    assert_eq!(
        log[8..12],
        ["write 40003000 4096", "write 40004000 904", "write 00000100 8", "jump 40003000"]
    );
    assert_eq!(log[12..], PROBE);
    let s = state.lock().unwrap();
    assert_eq!(s.entry, Some(0x4000_3000));
    assert_eq!(s.memory[2].1, [0x00, 0x01, 0, 0, 0x01, 0x01, 0, 0]);
    assert_eq!(Arc::strong_count(&state), 1);
}

#[test]
fn boards_are_told_apart_where_every_address_is_0() {
    // Windows: bus 0 and address 0 for every device, the ports its own.
    let at = |id: UsbId, port: u8| UsbDeviceInfo {
        bus: 0,
        address: 0,
        ports: vec![port],
        ..info(id, 0)
    };
    let state = Arc::new(Mutex::new(BoardState::default()));
    let present = [at(ID, 1), at(BOOT_ID, 2), at(BOOT_ID, 3)];
    let after = [at(ID, 1), at(ID, 2), at(ID, 3)];
    let found = scan(&present, &after, true, firmware, &state);
    assert_eq!(found.len(), 3, "the board that ran, and both that returned");
}

#[test]
fn a_board_that_does_not_return_is_given_up() {
    let state = Arc::new(Mutex::new(BoardState::default()));
    let found = scan(&[info(BOOT_ID, 5)], &[info(BOOT_ID, 5)], true, firmware, &state);
    assert!(found.is_empty());
    assert_eq!(taken(&state).last().map(String::as_str), Some("jump 40003000"));
}

#[test]
fn a_bad_image_fails_before_the_fx3_is_touched() {
    let state = Arc::new(Mutex::new(BoardState::default()));
    assert!(scan(&[info(BOOT_ID, 5)], &[info(ID, 9)], true, bad_firmware, &state).is_empty());
    assert_eq!(taken(&state), Vec::<String>::new());
    // A read back that differs ends the load: no jump.
    state.lock().unwrap().corrupts = true;
    assert!(scan(&[info(BOOT_ID, 5)], &[info(ID, 9)], true, firmware, &state).is_empty());
    assert_eq!(taken(&state), ["write 40003000 4096"]);
}

#[test]
fn conn_selects_among_the_devices() {
    let (t, state) = board();
    drop(t);
    let scan_conn = |conn: &str| {
        let mut host = Host {
            open: &mut |d| Ok(handle(d, &state)),
            list: &mut Vec::new,
            firmware,
            revision: None,
            pause: no_pause,
        };
        scan_on(Some(conn), &[info(ID, 9)], true, &mut host).len()
    };
    assert_eq!(scan_conn("3.9"), 1);
    assert_eq!(scan_conn("04b4.00f1"), 1);
    assert_eq!(scan_conn("3.8"), 0);
    assert_eq!(scan_conn("nonsense"), 0);
}

#[test]
fn the_open_keeps_a_design_that_runs_and_sets_the_thresholds() {
    let (t, state) = board();
    drop(t);
    let mut dev = device(&state, None).unwrap();
    taken(&state);
    dev.open().unwrap();
    // 1.65 V on a V1.0.1 is a duty of 1077 for both pods.
    assert_eq!(
        taken(&state),
        ["claim 0", "status", "r 00 64", "r 00 64", "w 0c 35043504", "r 00 64"]
    );
    // The same thresholds again: nothing is written.
    dev.close().unwrap();
    taken(&state);
    let mut dev = device(&state, None).unwrap();
    taken(&state);
    dev.open().unwrap();
    assert_eq!(taken(&state), ["claim 0", "status", "r 00 64", "r 00 64"]);
    // An open device is not opened again.
    dev.open().unwrap();
    assert_eq!(taken(&state), Vec::<String>::new());
}

#[test]
fn the_open_loads_an_fpga_that_holds_no_design_or_an_old_one() {
    for old in [false, true] {
        let (t, state) = board();
        drop(t);
        {
            let mut s = state.lock().unwrap();
            if old {
                s.regs[protocol::REG_VERSION] = 3;
            } else {
                s.configured = false;
            }
        }
        let mut dev = device(&state, None).unwrap();
        taken(&state);
        dev.open().unwrap();
        let log = taken(&state);
        let at = if old { 3 } else { 2 };
        assert_eq!(log[..2], ["claim 0", "status"]);
        assert_eq!(
            log[at..at + 9],
            [
                "fpga begin",
                "status",
                "fpga data 4096",
                "fpga data 904",
                "fpga end",
                "status",
                "r 00 64",
                "r 00 64",
                "r 00 64"
            ],
            "old design: {old}"
        );
    }
}

#[test]
fn a_design_too_old_after_the_load_fails_the_open() {
    let (t, state) = board();
    drop(t);
    {
        let mut s = state.lock().unwrap();
        s.configured = false;
        s.loads_version = 3;
    }
    let mut dev = device(&state, None).unwrap();
    assert!(matches!(dev.open(), Err(Error::Firmware(_))));
    assert!(!state.lock().unwrap().claimed, "a failed open left the board claimed");
}

#[test]
fn a_capture_left_running_is_stopped_at_the_open() {
    let (t, state) = board();
    drop(t);
    state.lock().unwrap().flags = protocol::FLAG_STREAM | protocol::FLAG_RUN;
    let mut dev = device(&state, None).unwrap();
    taken(&state);
    dev.open().unwrap();
    assert_eq!(taken(&state)[..4], ["claim 0", "status", "run 0", "stream stop"]);
}

#[test]
fn another_programs_claim_fails_the_open() {
    let (t, state) = board();
    let mut other = t;
    other.claim_interface(0).unwrap();
    let mut dev = device(&state, None).unwrap();
    assert!(matches!(dev.open(), Err(Error::Busy)));
}

#[test]
fn settings_are_checked_when_set() {
    let (mut dev, state) = open_board();
    let options: Vec<&str> = dev.options(None).unwrap().iter().map(|o| o.key.id()).collect();
    assert_eq!(
        options,
        [
            "continuous",
            "limit_samples",
            "limit_time",
            "conn",
            "samplerate",
            "voltage_threshold",
            "triggermatch",
            "captureratio"
        ]
    );
    assert_eq!(dev.options(Some("B")).unwrap().len(), 1);
    assert!(matches!(dev.options(Some("C")), Err(Error::ChannelGroup(_))));
    assert_eq!(dev.get(&Key::Conn, None).unwrap(), Value::Str("3.9".into()));
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(1_000_000));
    // Any rate up to the fastest, as the nearest the divider makes.
    dev.set(&Key::Samplerate, &Value::U64(3_000_000), None).unwrap();
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(2_985_074));
    assert!(dev.set(&Key::Samplerate, &Value::U64(0), None).is_err());
    assert!(dev.set(&Key::Samplerate, &Value::U64(200_000_001), None).is_err());
    dev.set(&Key::Samplerate, &Value::U64(200_000_000), None).unwrap();
    assert!(dev.set(&Key::CaptureRatio, &Value::U64(101), None).is_err());
    dev.set(&Key::CaptureRatio, &Value::U64(100), None).unwrap();
    dev.set(&Key::LimitMsec, &Value::U64(20), None).unwrap();
    assert_eq!(dev.get(&Key::LimitMsec, None).unwrap(), Value::U64(20));
    assert!(dev.get(&Key::Continuous, None).is_err());
    assert_eq!(
        dev.list(&Key::Samplerate, None).unwrap(),
        ValueList::U64(protocol::SAMPLERATES.to_vec())
    );
    assert_eq!(taken(&state), Vec::<String>::new());
}

#[test]
fn a_design_with_a_slower_clock_bounds_the_rates() {
    let (t, state) = board();
    drop(t);
    state.lock().unwrap().regs[protocol::REG_FASTEST] = 100;
    let mut dev = device(&state, None).unwrap();
    dev.set(&Key::Samplerate, &Value::U64(200_000_000), None).unwrap();
    dev.open().unwrap();
    // The rate set before the open is made one the design has.
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(100_000_000));
    assert!(dev.set(&Key::Samplerate, &Value::U64(200_000_000), None).is_err());
    // The list is the C driver's, whatever the design.
    assert_eq!(
        dev.list(&Key::Samplerate, None).unwrap(),
        ValueList::U64(protocol::SAMPLERATES.to_vec())
    );
}

#[test]
fn each_pod_has_its_threshold() {
    let (mut dev, state) = open_board();
    let t = |v| Value::RangeF64(v, v);
    assert_eq!(dev.get(&Key::VoltageThreshold, None).unwrap(), t(1.65));
    dev.set(&Key::VoltageThreshold, &t(2.5), Some("B")).unwrap();
    // Pod A keeps its duty of 1077; 2.5 V is 1633. Written, and read back.
    assert_eq!(taken(&state), ["r 00 64", "w 0c 35046106", "r 00 64"]);
    assert_eq!(dev.get(&Key::VoltageThreshold, Some("A")).unwrap(), t(1.65));
    assert_eq!(dev.get(&Key::VoltageThreshold, Some("B")).unwrap(), t(2.5));
    // For the device: pod A's.
    assert_eq!(dev.get(&Key::VoltageThreshold, None).unwrap(), t(1.65));
    // Two numbers: midway. For the device: both pods.
    dev.set(&Key::VoltageThreshold, &Value::RangeF64(0.8, 1.0), None).unwrap();
    assert_eq!(dev.get(&Key::VoltageThreshold, Some("B")).unwrap(), t(0.9));
    taken(&state);
    for bad in [Value::RangeF64(0.2, 0.2), Value::RangeF64(6.1, 6.1), Value::RangeF64(2.0, 1.0)] {
        assert!(dev.set(&Key::VoltageThreshold, &bad, None).is_err(), "{bad:?}");
    }
    assert!(matches!(
        dev.set(&Key::VoltageThreshold, &t(1.0), Some("C")),
        Err(Error::ChannelGroup(_))
    ));
    assert_eq!(taken(&state), Vec::<String>::new());
    let ValueList::RangeF64(list) = dev.list(&Key::VoltageThreshold, Some("A")).unwrap() else {
        panic!()
    };
    assert_eq!(list.len(), 8);
    assert_eq!(list[7], (6.0, 6.0));
}

#[test]
fn a_v1_0_0_takes_thresholds_to_3_volts() {
    let (t, state) = board();
    drop(t);
    state.lock().unwrap().mark = Some(0);
    let mut dev = device(&state, None).unwrap();
    let ValueList::RangeF64(list) = dev.list(&Key::VoltageThreshold, None).unwrap() else {
        panic!()
    };
    assert_eq!(list.last(), Some(&(2.5, 2.5)));
    assert!(dev.set(&Key::VoltageThreshold, &Value::RangeF64(4.0, 4.0), None).is_err());
    // Not open: kept for the open, nothing sent.
    taken(&state);
    dev.set(&Key::VoltageThreshold, &Value::RangeF64(3.0, 3.0), None).unwrap();
    assert_eq!(taken(&state), Vec::<String>::new());
    dev.open().unwrap();
    // 3.0 V of 3.1287 V: a duty of 3928.
    assert!(taken(&state).contains(&"w 0c 580f580f".to_owned()));
}

#[test]
fn a_capture_writes_its_registers_and_ends_at_the_fpgas_done() {
    let (mut dev, state) = open_board();
    dev.set(&Key::LimitSamples, &Value::U64(6), None).unwrap();
    {
        let mut s = state.lock().unwrap();
        let mut data = word(0x0001, 1);
        data.extend(word(0x8002, 3));
        s.transfers.push_back(Ok(data));
        s.regs[protocol::REG_WORDS] = 2;
    }
    let packets = capture(&mut dev);
    assert_eq!(packets, [logic(&[1, 1, 0x8002, 0x8002, 0x8002, 0x8002]), Packet::End]);
    let log = taken(&state);
    assert_eq!(
        log[..14],
        [
            "status",
            "r 00 64",
            "w 04 01",
            "w 08 c70000",
            "w 10 0600000000",
            "w 20 0010",
            "w 30 00000000",
            "w 80 00000000000000000000000000000000",
            "w 2e 0000",
            "r 00 64",
            "port start",
            "stream stop",
            "stream start 16 8",
            "stream 81 8x81920",
        ]
    );
    assert_eq!(log[14], "run 1");
    // Polls until the FPGA is done, then the end, and the check after it.
    let rest: Vec<&str> = log[15..].iter().map(String::as_str).filter(|l| *l != "status").collect();
    assert_eq!(rest, ["run 0", "stream end", "run 0", "stream stop", "r 00 64"]);
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(1_000_000));
    // The board is the device's again.
    dev.set(&Key::VoltageThreshold, &Value::RangeF64(1.0, 1.0), None).unwrap();
}

#[test]
fn a_stop_ends_a_capture_with_no_limit() {
    let (mut dev, state) = open_board();
    {
        let mut s = state.lock().unwrap();
        s.done_after = None;
        s.transfers.push_back(Ok(word(5, 2)));
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1024);
    dev.start(PacketSink::new(tx, 0)).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    dev.stop().unwrap();
    assert_eq!(until_end(&rx), [logic(&[5, 5, 5]), Packet::End]);
    let log = taken(&state);
    assert!(log.contains(&"w 10 0000000000".to_owned()));
    let end: Vec<&str> = log.iter().map(String::as_str).filter(|l| *l != "status").collect();
    assert_eq!(end[end.len() - 5..], ["run 0", "stream end", "run 0", "stream stop", "r 00 64"]);
}

#[test]
fn a_time_limit_is_a_number_of_samples() {
    let (mut dev, state) = open_board();
    dev.set(&Key::LimitMsec, &Value::U64(3), None).unwrap();
    dev.set(&Key::LimitSamples, &Value::U64(10_000), None).unwrap();
    capture(&mut dev);
    // 3 ms at 1 MHz: 3000 samples, the fewer of the two.
    assert!(taken(&state).contains(&"w 10 b80b000000".to_owned()));
}

#[test]
fn the_trigger_marker_goes_where_the_fpga_says() {
    let (mut dev, state) = open_board();
    dev.set(&Key::LimitSamples, &Value::U64(10), None).unwrap();
    dev.set(&Key::CaptureRatio, &Value::U64(40), None).unwrap();
    dev.set_trigger(Some(trigger(vec![
        stage(&[(0, TriggerMatch::One), (9, TriggerMatch::Zero)]),
        stage(&[(15, TriggerMatch::Falling), (1, TriggerMatch::One)]),
    ])))
    .unwrap();
    {
        let mut s = state.lock().unwrap();
        s.done_after = None;
        // Three words of 3 samples before the trigger's, which the FPGA
        // says once the word has gone out.
        let mut data = Vec::new();
        for v in 1..=3 {
            data.extend(word(v, 2));
        }
        data.extend(word(9, 1));
        data.extend(word(10, 9));
        s.transfers.push_back(Ok(data));
        s.regs[protocol::REG_TRIGGER] = 3;
        s.regs[protocol::REG_WORDS_BEFORE] = 3;
        s.regs[protocol::REG_WORDS] = 5;
    }
    let packets = capture(&mut dev);
    assert_eq!(
        packets,
        [logic(&[2, 3, 3, 3]), Packet::Trigger, logic(&[9, 9, 10, 10, 10, 10]), Packet::End]
    );
    let log = taken(&state);
    // 10 samples from the trigger on, 4 words kept before it, 2 stages.
    for line in [
        "w 10 0a00000000",
        "w 30 00020400",
        "w 38 00",
        "w 40 01020100000000000000000000000000",
        "w 39 00",
        "w 50 02000200000000800000000000000000",
        "r 40 16",
        "r 50 16",
        "r 18 32",
    ] {
        assert!(log.contains(&line.to_owned()), "{line} in {log:?}");
    }
    // The capture is whole: it is ended without the FPGA's done.
    assert!(log.contains(&"stream end".to_owned()));
}

#[test]
fn a_trigger_the_fpga_cannot_wait_for_is_refused() {
    let (mut dev, state) = open_board();
    let two_edges = trigger(vec![stage(&[(0, TriggerMatch::Rising), (1, TriggerMatch::Falling)])]);
    assert!(dev.check_capture(Some(&two_edges)).is_err());
    dev.set_trigger(Some(two_edges)).unwrap();
    let (tx, _rx) = std::sync::mpsc::sync_channel(8);
    assert!(dev.start(PacketSink::new(tx, 0)).is_err());
    // Asked and refused before a register was written.
    assert_eq!(taken(&state), ["status", "r 00 64"]);
    // More stages than the board has.
    let five = trigger((0..5).map(|i| stage(&[(i, TriggerMatch::One)])).collect());
    assert!(dev.set_trigger(Some(five)).is_err());
    // A design with fewer stages than the driver knows of.
    state.lock().unwrap().regs[protocol::REG_STAGES] = 1;
    dev.close().unwrap();
    dev.pending = Some(handle(&info(ID, 9), &state));
    dev.open().unwrap();
    let two = trigger((0..2).map(|i| stage(&[(i, TriggerMatch::One)])).collect());
    assert!(dev.check_capture(Some(&two)).is_err());
    // A match on a channel that is off does not count.
    dev.enable_channel(1, false).unwrap();
    assert!(dev.check_capture(Some(&two)).is_ok());
}

#[test]
fn a_busy_board_does_not_start() {
    let (mut dev, state) = open_board();
    state.lock().unwrap().regs[protocol::REG_STATUS] |= 1 << 5;
    let (tx, _rx) = std::sync::mpsc::sync_channel(8);
    assert!(dev.start(PacketSink::new(tx, 0)).is_err());
    assert_eq!(taken(&state), ["status", "r 00 64"]);
    // Still open, and still the device's.
    state.lock().unwrap().regs[protocol::REG_STATUS] = protocol::ST_LOCKED;
    capture(&mut dev);
}

#[test]
fn a_read_that_fails_fails_the_capture() {
    let (mut dev, state) = open_board();
    {
        let mut s = state.lock().unwrap();
        s.done_after = None;
        s.transfers.push_back(Ok(word(1, 0)));
        s.transfers.push_back(Err(Error::Disconnected));
        // Not passed on after the failure.
        s.transfers.push_back(Ok(word(2, 0)));
    }
    let packets = capture(&mut dev);
    assert_eq!(packets.len(), 3, "{packets:?}");
    assert_eq!(packets[0], logic(&[1]));
    assert!(matches!(packets[1], Packet::Failed(_)));
    // The stream is stopped all the same.
    assert!(taken(&state).contains(&"stream stop".to_owned()));
}

#[test]
fn reads_that_cannot_be_queued_leave_no_stream_running() {
    let (mut dev, state) = open_board();
    state.lock().unwrap().no_stream = true;
    let (tx, _rx) = std::sync::mpsc::sync_channel(8);
    assert!(dev.start(PacketSink::new(tx, 0)).is_err());
    let log = taken(&state);
    let from = log.iter().position(|l| l.starts_with("stream 81 ")).expect("the reads were tried");
    assert_eq!(log[from + 1..], ["run 0", "stream stop"], "{log:?}");
    // The board is the device's again.
    dev.set(&Key::VoltageThreshold, &Value::RangeF64(1.0, 1.0), None).unwrap();
}

#[test]
fn a_slow_rate_keeps_its_divider_from_capture_to_capture() {
    let (mut dev, state) = open_board();
    dev.set(&Key::Samplerate, &Value::U64(31), None).unwrap();
    dev.set(&Key::LimitSamples, &Value::U64(1), None).unwrap();
    // 200 MHz / 6451613 is 30.99 Hz, said in whole hertz.
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(30));
    for _ in 0..3 {
        capture(&mut dev);
        // The divider of the 31 Hz asked for, not of the 30 Hz it is
        // called: the C driver's would be 6666666, then 6896551.
        assert!(taken(&state).contains(&"w 08 9c7162".to_owned()));
        assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(30));
    }
}

#[test]
fn a_read_cut_by_the_backend_is_not_the_end_of_the_data() {
    let ending = |cut: bool| Capture {
        decoder: Stream::default(),
        transfer_size: 16384,
        packet_size: 1024,
        stream: None,
        cut,
        state: State::Ending,
        ended: false,
        maybe_ended: None,
        failure: None,
        listening: Arc::new(AtomicBool::new(true)),
        last_data: Instant::now(),
        last_poll: Instant::now(),
        ending: Instant::now(),
    };
    // A read of whole packets that is not full: the data's last read is
    // one, and it is the end where reads come back as the board ends them.
    let packet = word(2, 0).repeat(256);
    let mut c = ending(false);
    c.received(&packet);
    assert!(c.ended);
    // Where the backend cuts reads it may be a cut one: data follows.
    let mut c = ending(true);
    c.received(&packet);
    assert!(!c.ended && c.maybe_ended.is_some());
    c.reads();
    assert!(!c.ended, "not before it has settled");
    c.received(&word(3, 0));
    assert!(!c.ended && c.maybe_ended.is_none());
    assert_eq!(c.decoder.words_received, 257);
    // The empty packet is the end on any backend.
    c.received(&[]);
    assert!(c.ended);
    // And with nothing after it, such a read is the end once it settled.
    let mut c = ending(true);
    c.received(&packet);
    c.maybe_ended = Some(Instant::now().checked_sub(protocol::END_SETTLE).unwrap());
    c.reads();
    assert!(c.ended);
}

#[test]
fn a_close_does_not_wait_on_a_queue_nobody_reads() {
    let (dev, state) = open_board();
    {
        let mut s = state.lock().unwrap();
        s.done_after = None;
        // More packets than the queue of one takes.
        for _ in 0..40 {
            s.transfers.push_back(Ok(word(7, 0xffff)));
        }
    }
    crate::core::device::close_with_an_unread_queue(
        Box::new(dev),
        Duration::from_millis(100),
        Duration::from_secs(30),
    );
}
