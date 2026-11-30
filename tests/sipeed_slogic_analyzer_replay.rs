// Copyright (C) 2026 Miguel Angel Ajo Pelayo <miguelangel@ajo.es>

//! The driver against a session recorded on a real Sipeed `SLogic16` U3 on a
//! 5 Gbit/s port: the scan's read of the serial number, the open, and a
//! capture of the analyzer's own Emulation pattern, whose samples are
//! known.

use oxrok::core::session::Flow;
use oxrok::core::{Device, Key, Packet, Session, Value, ValueList};
use oxrok::drivers::sipeed_slogic_analyzer::SlogicDevice;
use oxrok::usb::record::Replay;

const RECORDING: &str = include_str!("fixtures/sipeed_slogic_analyzer/hw-emulation-16ch-20m.txt");

#[test]
fn a_capture_recorded_on_a_slogic16_u3_replays() {
    let replay = Replay::from_text(RECORDING).unwrap();
    let mut dev = SlogicDevice::from_transport(Box::new(replay)).unwrap();
    // The link names the device, and all of a 16U3's rates are there at
    // 5 Gbit/s.
    let info = dev.info();
    assert_eq!(
        (info.vendor.as_str(), info.model.as_str(), info.serial.as_str()),
        ("(5G)", "SLogic16 U3", "202610230557")
    );
    assert_eq!(dev.get(&Key::Samplerate, None).unwrap(), Value::U64(200_000_000));
    let ValueList::U64(rates) = dev.list(&Key::Samplerate, None).unwrap() else { panic!() };
    assert_eq!((rates.len(), rates[0], rates[12]), (13, 5_000_000, 200_000_000));

    dev.open().unwrap();
    dev.set(&Key::PatternMode, &Value::Str("Emulation".into()), None).unwrap();
    dev.set(&Key::Samplerate, &Value::U64(20_000_000), None).unwrap();
    dev.set(&Key::LimitSamples, &Value::U64(1000), None).unwrap();
    let mut session = Session::new();
    session.add_device(Box::new(dev));
    let mut samples = Vec::new();
    session
        .run(|_, p| {
            if let Packet::Logic(l) = p {
                assert_eq!(l.unit_size, 2);
                samples.extend(l.data.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])));
            }
            Flow::Continue
        })
        .unwrap();
    // The pattern as the vendor's self test has it: a counter from 0 with
    // its bits 0 to 2 inverted, after the 4 bytes the driver drops.
    assert_eq!(samples, (0..1000).map(|c| c ^ 7).collect::<Vec<u16>>());
}
