//! Ports of the Mac app's NothingKitChecks.
use nothing_kit::frame::{crc16, encode, FrameParser};
use nothing_kit::*;

fn level(level: u8, charging: bool) -> Option<BatteryLevel> {
    Some(BatteryLevel { level, charging })
}

#[test]
fn framing() {
    assert_eq!(crc16(b"123456789"), 0x4B37);
    let frame = encode(cmd::GET_BATTERY, &[], 7);
    assert_eq!(frame.len(), 10);
    assert_eq!(frame[..8], [0x55, 0x60, 0x01, 0x07, 0xC0, 0, 0, 7]);

    // Leading junk is skipped.
    let parsed = FrameParser::default().push(&[&[0, 0x12][..], &frame].concat());
    assert_eq!((parsed.len(), parsed[0].command, parsed[0].operation_id), (1, cmd::GET_BATTERY, 7));
}

/// Every split point must give the same frames, even with 0x55 in the payload
/// or a split between a frame and its CRC.
#[test]
fn split_delivery() {
    let a = encode(0x4007, &[3, 2, 0x55, 3, 0xD0, 4, 0x40], 1);
    let b = encode(cmd::GET_BATTERY, &[], 0x55);
    let stream = [a, b].concat();
    let whole = FrameParser::default().push(&stream);
    assert_eq!(whole.len(), 2);
    for i in 0..stream.len() {
        let mut parser = FrameParser::default();
        let mut frames = parser.push(&stream[..i]);
        frames.extend(parser.push(&stream[i..]));
        assert_eq!(frames, whole, "split at {i}");
    }
}

#[test]
fn frame_without_crc_flag() {
    let mut raw = encode(0x4027, &[1], 1);
    raw[1] = 0x40;
    raw.truncate(raw.len() - 2);
    assert_eq!(FrameParser::default().push(&raw).len(), 1);
}

#[test]
fn battery() {
    let b = decode_battery(&[3, 2, 0x55, 3, 0xD0, 4, 0x40]);
    assert_eq!((b.left, b.right, b.case, b.single), (level(85, false), level(80, true), level(64, false), None));
    assert_eq!(decode_battery(&[]), Battery::default());
    assert_eq!(decode_battery(&[9, 2]), Battery::default());
}

#[test]
fn noise_and_bass() {
    assert_eq!(encode_noise(Noise::Anc(AncStrength::Mid)), [1, 2, 0]);
    for code in [1, 2, 3, 4, 5, 7] {
        assert_eq!(encode_noise(decode_noise(&[1, code]).unwrap())[1], code);
    }
    assert_eq!(decode_noise(&[1, 9]), None);

    let on = |level| Bass { enabled: true, level };
    assert_eq!(encode_bass(on(3), 5), [1, 6]);
    assert_eq!(encode_bass(on(2), 3), [1, 10]);
    assert_eq!(encode_bass(Bass { enabled: false, level: 2 }, 3), [0, 0]);
    assert_eq!(decode_bass(&[1, 8], 5), (true, Some(4)));
    assert_eq!(decode_bass(&[1, 5], 3), (true, Some(1)));
    assert_eq!(decode_bass(&[0, 0], 3), (false, None));
}

#[test]
fn equalizer_and_spatial() {
    let eq = CustomEq { bass: 4, mid: -2, treble: 6 };
    let payload = encode_custom_eq(eq, 6900);
    assert_eq!(payload.len(), 1 + 4 + 3 * 13 + 9);
    assert_eq!(payload[1..5], (-6.0f32).to_le_bytes());
    assert_eq!(decode_custom_eq(&payload), eq);
    decode_custom_eq(&payload[..20]); // truncated: no panic

    assert_eq!(SpatialMode::from_mask(6), [SpatialMode::Off, SpatialMode::Fixed]);
    assert!(SpatialMode::from_mask(0).is_empty());
    for mode in SpatialMode::ALL {
        assert_eq!(decode_spatial(&mode.wire()), mode);
    }
}

#[test]
fn dual_connection() {
    let p = [&[0, 0, 2, 0x11, 1, 2, 3, 4, 5, 6, 2][..], b"PC", &[0, 9, 8, 7, 6, 5, 4, 5], b"Pixel"].concat();
    let d = decode_dual_list(&p);
    assert_eq!((d.len(), d[0].name.as_str(), d[0].is_self, d[0].connected), (2, "PC", true, true));
    assert_eq!((d[1].name.as_str(), d[1].is_self, d[1].connected), ("Pixel", false, false));
    for end in 0..p.len() {
        decode_dual_list(&p[..end]); // truncated: no panic
    }
    assert_eq!(encode_dual_connect([1, 2, 3, 4, 5, 6], true), [1, 1, 2, 3, 4, 5, 6]);
    assert_eq!(decode_dual_event(&[1, 1, 2, 3, 4, 5, 6]), Some(([1, 2, 3, 4, 5, 6], true)));
    assert_eq!(decode_dual_event(&[1, 1]), None);
}

#[test]
fn gestures_and_info() {
    let g = decode_gestures(&[2, 2, 1, 2, 9, 3, 1, 7, 22]);
    assert_eq!((g.len(), g[1].device, g[1].kind, g[1].action), (2, 3, 7, 22));
    for code in [10, 20, 21, 22] {
        assert_eq!(NoiseCycle::from_code(code).unwrap().code(), Some(code));
    }
    assert_eq!(NoiseCycle { anc: true, transparency: false, off: false }.code(), None);
    assert_eq!(GestureChoice::from_code(22), GestureChoice::NoiseControl);

    assert_eq!(decode_firmware(b"1.0.3.124\0\0").as_deref(), Some("1.0.3.124"));
    assert_eq!(decode_serial(b"2,1,abc\n2,4,SH12345678\n").as_deref(), Some("SH12345678"));
    assert_eq!(decode_serial(b"2,1,abc"), None);
    assert_eq!(decode_ear_tip(&[0, 1]), (EarTipFit::Good, EarTipFit::Poor));
    assert_eq!(decode_ear_tip(&[2]), (EarTipFit::NotInEar, EarTipFit::NotInEar));
}

#[test]
fn models() {
    let plus = Capabilities::for_name("CMF Buds 2 Plus");
    assert_eq!((plus.eq.style, plus.eq.custom_id, plus.gestures.len()), (EqStyle::Listening, Some(6), 4));
    assert_eq!(plus.strengths, [AncStrength::Low, AncStrength::Mid, AncStrength::High, AncStrength::Adaptive]);
    let buds = Capabilities::for_name("CMF Buds");
    assert!(buds.gestures.is_empty() && buds.dual_restarts);
    let ear1 = Capabilities::for_name("Nothing ear (1)");
    assert!(ear1.ring == RingStyle::Single && ear1.eq.custom_id.is_none() && !ear1.dual && !ear1.ear_tip_test);
    assert!(Capabilities::for_name("Nothing Headphone (1) Pro").bass_steps == 0);

    assert!(!Capabilities::is_recognized("Sony WH-1000XM5"));
    assert!(Capabilities::looks_like_earbuds("Nothing Ear (9)"));
    assert!(!Capabilities::looks_like_earbuds("AirPods Pro"));
}

#[test]
fn low_battery_alerts() {
    let mut t = LowBatteryTracker::default();
    let mut left = |l, charging| {
        t.update(&Battery { left: level(l, charging), ..Default::default() }).first().map(|a| a.threshold)
    };
    assert_eq!(left(50, false), None);
    assert_eq!(left(20, false), Some(20));
    assert_eq!(left(19, false), None);
    assert_eq!(left(21, false), None); // small bounce doesn't re-arm
    assert_eq!(left(10, false), Some(10));
    assert_eq!(left(4, false), None);
    assert_eq!(left(4, true), None);
    assert_eq!(left(15, false), Some(20)); // re-armed by charging

    let mut t = LowBatteryTracker::default();
    let both = Battery { left: level(8, false), right: level(9, false), ..Default::default() };
    assert_eq!(t.update(&both).len(), 2);
    let better = Battery { left: level(15, false), ..Default::default() };
    assert_eq!(t.update(&better)[0].threshold, 20); // 5+ points re-arms
}
