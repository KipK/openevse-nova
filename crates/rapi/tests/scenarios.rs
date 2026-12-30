//! One test per scenario of `specs/rapi-protocol/spec.md`.
use rapi::typed::{self, CurrentResult, Suffix, Variant};
use rapi::*;

/// Build a received line `$<body>^XK` (no CR) with a valid checksum.
fn rx(body: &str) -> Vec<u8> {
    let mut line = format!("${body}").into_bytes();
    let sum = checksum(&line);
    line.extend_from_slice(format!("^{sum:02X}").as_bytes());
    line
}

fn feed(reader: &mut LineReader, bytes: &[u8]) -> Vec<Vec<u8>> {
    bytes
        .iter()
        .filter_map(|&b| reader.push(b).map(<[u8]>::to_vec))
        .collect()
}

fn reply(line: &[u8]) -> Reply {
    match decode(line) {
        Ok(Inbound::Reply(r)) => r,
        other => panic!("expected reply, got {other:?}"),
    }
}

fn seq(n: u8) -> SeqId {
    SeqId::new(n).unwrap()
}

#[test]
fn scenario_encode_a_command_with_arguments() {
    let frame = encode(&Command::SetCurrentVolatile(16), seq(0x2A)).unwrap();
    let mut expected = b"$SC 16 V :2A".to_vec();
    let sum = checksum(&expected);
    expected.extend_from_slice(format!("^{sum:02X}\r").as_bytes());
    assert_eq!(frame.as_bytes(), expected.as_slice());
    assert_eq!(frame.as_bytes().iter().filter(|&&b| b == b'\r').count(), 1);
}

#[test]
fn scenario_sequence_id_zero_is_never_used() {
    assert_eq!(SeqId::new(0), None);
    assert_eq!(SeqId::new(0xFF).unwrap().next(), SeqId::FIRST);
    assert_eq!(SeqId::FIRST.get(), 1);
    let mut s = SeqId::FIRST;
    for _ in 0..1000 {
        s = s.next();
        assert_ne!(s.get(), 0);
    }
}

#[test]
fn scenario_over_long_lcd_text_is_rejected() {
    // "$FP 0 0 " (8) + text + " :2A" (4) + "^XX" (3); the limit is 31.
    let ok = Command::lcd_print(0, 0, "abcdefghijkl").unwrap(); // 8+12+4+3 = 27
    assert!(encode(&ok, seq(0x2A)).is_ok());
    let exactly_31 = Command::lcd_print(0, 0, "abcdefghijklmnop").unwrap(); // 16 chars -> 31
    assert_eq!(
        encode(&exactly_31, seq(0x2A)).unwrap().as_bytes().len(),
        32 // 31 + CR
    );
    let two_digit_y = Command::lcd_print(0, 10, "abcdefghijklmnop").unwrap(); // 32 bytes
    assert_eq!(encode(&two_digit_y, seq(1)), Err(EncodeError::FrameTooLong));
}

#[test]
fn scenario_too_many_tokens_is_rejected() {
    // FP + x + y + 6 words + :SS = 10 tokens ok; 7 words = 11 tokens.
    let ten = Command::lcd_print(0, 0, "a b c d e f").unwrap();
    assert!(encode(&ten, seq(1)).is_ok());
    let eleven = Command::lcd_print(0, 0, "a b c d e f g").unwrap();
    // The word limit is part of the text check, so it is refused before the token count.
    assert_eq!(encode(&eleven, seq(1)), Err(EncodeError::InvalidArgument));
}

#[test]
fn scenario_write_once_hardware_max_is_blocked() {
    // `SC n M` is an `InstallerCommand`, encodable only with a grant (design D13; tested in
    // the rapi unit tests). Here we check that no normal command encodes to `SC n M`.
    for a in 0..=255u8 {
        if let Ok(f) = encode(&Command::SetCurrentVolatile(a), SeqId::FIRST) {
            assert!(f.as_bytes().starts_with(b"$SC "));
            assert!(f.as_bytes().windows(3).any(|w| w == b" V "));
            assert!(!f.as_bytes().windows(3).any(|w| w == b" M "));
        }
    }
}

#[test]
fn scenario_a_safety_check_is_installer_only() {
    for feature in [
        Feature::DiodeCheck,
        Feature::GfiSelfTest,
        Feature::GroundCheck,
        Feature::StuckRelayCheck,
        Feature::TempCheck,
        Feature::VentRequired,
        Feature::OverCurrentCheck,
        Feature::ZeroCrossingRelay,
        Feature::BootLock,
    ] {
        for enabled in [false, true] {
            let cmd = Command::SetFeature { feature, enabled };
            assert_eq!(encode(&cmd, SeqId::FIRST), Err(EncodeError::Forbidden));
        }
    }
}

#[test]
fn scenario_boot_junk_is_ignored() {
    let mut r = LineReader::new();
    let mut bytes = b"0\r\n".to_vec();
    bytes.extend_from_slice(&rx("AB 00 9.0.0.core"));
    bytes.push(b'\r');
    let lines = feed(&mut r, &bytes);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with(b"$AB 00 9.0.0.core^"));
    match decode(&lines[0]).unwrap() {
        Inbound::Event(Event::Boot(b)) => {
            assert_eq!(b.postcode, 0);
            assert_eq!(b.version.as_str(), "9.0.0.core");
        }
        other => panic!("{other:?}"),
    }
    // The junk alone yields nothing.
    assert!(feed(&mut LineReader::new(), b"0\r\n1\r\n").is_empty());
}

#[test]
fn scenario_restart_on_a_new_dollar_sign() {
    let mut bytes = b"$OK 12".to_vec();
    bytes.extend_from_slice(&rx("AT 03 03 16 0100"));
    bytes.push(b'\r');
    let lines = feed(&mut LineReader::new(), &bytes);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with(b"$AT 03 03 16 0100^"));
}

#[test]
fn lf_ignored_and_overlong_line_dropped() {
    let mut r = LineReader::new();
    let mut bytes = b"$GS".to_vec();
    bytes.extend(core::iter::repeat_n(b'x', 200));
    bytes.push(b'\r');
    assert!(feed(&mut r, &bytes).is_empty());
    assert_eq!(r.dropped_lines(), 1);
    // Reader recovers; LF inside a line is ignored.
    let lines = feed(&mut r, b"$OK\n 1\r");
    assert_eq!(lines, vec![b"$OK 1".to_vec()]);
}

#[test]
fn scenario_corrupted_response() {
    let line = b"$OK 9.0.0.core 6.0.0 :05^00";
    assert_ne!(checksum(b"$OK 9.0.0.core 6.0.0 :05"), 0);
    assert_eq!(decode(line), Ok(Inbound::Corrupt));
    // Case-insensitive hex digits on a good checksum.
    let good = rx("OK 1 :05");
    let lower = String::from_utf8(good)
        .unwrap()
        .to_lowercase()
        .replace("ok", "OK");
    assert!(matches!(decode(lower.as_bytes()), Ok(Inbound::Reply(_))));
    // No checksum at all.
    assert_eq!(decode(b"$OK 1 :05"), Ok(Inbound::Unchecked));
}

#[test]
fn scenario_matching_response() {
    let r = reply(&rx("OK 1 :2A"));
    assert_eq!(correlate(seq(0x2A), &r), Correlation::Matched);
    assert_eq!(r.data.as_str(), "1");
}

#[test]
fn scenario_stale_response() {
    let r = reply(&rx("OK :2A"));
    assert_eq!(correlate(seq(0x2B), &r), Correlation::Stale);
    let no_seq_ok = reply(&rx("OK 1"));
    assert_eq!(correlate(seq(0x2B), &no_seq_ok), Correlation::Stale);
}

#[test]
fn scenario_controller_could_not_read_our_command() {
    let r = reply(&rx("NK"));
    assert_eq!(r.seq, None);
    assert_eq!(correlate(seq(7), &r), Correlation::ControllerChecksumError);
}

#[test]
fn scenario_state_change_arrives_before_the_response() {
    let pending = seq(0x10);
    let at = decode(&rx("AT 03 03 16 0140")).unwrap();
    match at {
        Inbound::Event(Event::State(s)) => {
            assert_eq!(
                (s.state, s.pilot, s.current_a, s.vflags),
                (3, 3, 16, 0x0140)
            );
        }
        other => panic!("{other:?}"),
    }
    // An event is not a Reply: it cannot reach `correlate`. The command completes on $OK.
    let ok = reply(&rx("OK :10"));
    assert_eq!(correlate(pending, &ok), Correlation::Matched);
}

#[test]
fn scenario_controller_reboot() {
    match decode(&rx("AB 00 8.2.3.T2")).unwrap() {
        Inbound::Event(Event::Boot(b)) => {
            assert_eq!(b.postcode, 0);
            assert_eq!(b.version.as_str(), "8.2.3.T2");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn async_button_and_wifi_events() {
    assert_eq!(
        decode(&rx("AN 1")),
        Ok(Inbound::Event(Event::Button { long_press: true }))
    );
    assert_eq!(
        decode(&rx("AN 0")),
        Ok(Inbound::Event(Event::Button { long_press: false }))
    );
    assert_eq!(
        decode(&rx("WF 0a")),
        Ok(Inbound::Event(Event::Wifi { mode: 10 }))
    );
}

#[test]
fn scenario_status_reply() {
    let r = reply(&rx("OK 03 1234 03 0140"));
    let s = typed::status(&r.data).unwrap();
    assert_eq!(
        (s.state, s.elapsed_s, s.pilot, s.vflags),
        (3, 1234, 3, 0x0140)
    );
}

#[test]
fn scenario_clamped_current_is_reported() {
    let r = reply(&rx("NK 32 :03"));
    assert_eq!(typed::current_result(&r), Ok(CurrentResult::Clamped(32)));
    let r = reply(&rx("OK 16 :03"));
    assert_eq!(typed::current_result(&r), Ok(CurrentResult::Applied(16)));
    let r = reply(&rx("NK :03"));
    assert_eq!(typed::current_result(&r), Ok(CurrentResult::Rejected));
}

#[test]
fn scenario_absent_temperature_sensor() {
    let t = typed::temperatures("-2560 235 -2560").unwrap();
    assert_eq!(t.ds3231_deci_c, None);
    assert_eq!(t.mcp9808_deci_c, Some(235));
    assert_eq!(t.tmp007_deci_c, None);
}

#[test]
fn typed_replies_use_the_right_base() {
    let g = typed::meter("15980 238000").unwrap();
    assert_eq!((g.current_ma, g.voltage_mv), (15980, 238000));
    let u = typed::energy("36000 123456").unwrap();
    assert_eq!((u.session_ws, u.total_wh), (36000, 123456));
    let c = typed::current_range("6 32 16 32").unwrap();
    assert_eq!((c.min_a, c.hw_max_a, c.current_a, c.max_a), (6, 32, 16, 32));
    // GE: decimal amps, hex flags. GF: all hex.
    let e = typed::settings("16 0120").unwrap();
    assert_eq!((e.current_a, e.flags), (16, 0x120));
    let f = typed::fault_counters("a 0 1f").unwrap();
    assert_eq!(
        (f.gfi_trips, f.no_ground_trips, f.stuck_relay_trips),
        (10, 0, 31)
    );
    let h = typed::heartbeat("60 6 0").unwrap();
    assert_eq!((h.interval_s, h.fallback_a, h.trigger), (60, 6, 0));
    assert!(typed::status("03 12 03").is_err());
    assert!(typed::status("zz 12 03 0140").is_err());
    assert!(typed::status("03 -1 03 0140").is_err());
}

#[test]
fn scenario_emonevse_v8() {
    let r = reply(&rx("OK 8.2.3.T2 5.2.1"));
    let v = typed::version(&r.data).unwrap();
    assert_eq!(
        v.variant,
        Variant::Known {
            generation: 8,
            minor: 2,
            patch: 3,
            suffix: Suffix::T2,
            tested: true
        }
    );
    assert_eq!(v.rapi.as_str(), "5.2.1");
}

#[test]
fn scenario_unknown_version_string() {
    let v = typed::version("7.1.3 5.0.1").unwrap();
    assert_eq!(
        v.variant,
        Variant::Known {
            generation: 7,
            minor: 1,
            patch: 3,
            suffix: Suffix::None,
            tested: false
        }
    );
    assert_eq!(Variant::parse("banana"), Variant::Unknown);
    for v in ["1.2", "9.4.", "9.4.core", "9.4.300", "9..3"] {
        assert_eq!(Variant::parse(v), Variant::Unknown, "{v}");
    }
    // An unknown suffix keeps generation, minor and patch; extra parts fold into it.
    for v in [
        "9.0.0.weird",
        "9.0.0.EU.x",
        "9.4.3.core.lcd",
        "9.4.3-rc1",
        "9.4.3_core",
    ] {
        assert!(matches!(
            Variant::parse(v),
            Variant::Known {
                generation: 9,
                suffix: Suffix::Other,
                tested: true,
                ..
            }
        ));
    }
    // The test charger's v8.2 board (L3, 2026-12-16): a tested v8 controller.
    let eu = Variant::parse("8.2.3.EU");
    assert_eq!(
        eu,
        Variant::Known {
            generation: 8,
            minor: 2,
            patch: 3,
            suffix: Suffix::Eu,
            tested: true
        }
    );
    assert_eq!(
        rapi::link::variant::Family::of(&eu),
        rapi::link::variant::Family::V8
    );
    assert!(matches!(
        Variant::parse("9.0.0.noWIFI"),
        Variant::Known {
            suffix: Suffix::NoWifi,
            ..
        }
    ));
}

/// The test charger's development build (L3, 2026-12-26). The version shown keeps its prefix.
#[test]
fn scenario_development_build() {
    let v = typed::version("D9.0.0.legacy 6.0.0").unwrap();
    assert_eq!(v.firmware, "D9.0.0.legacy");
    assert_eq!(
        v.variant,
        Variant::Known {
            generation: 9,
            minor: 0,
            patch: 0,
            suffix: Suffix::Legacy,
            tested: true
        }
    );
    assert_eq!(Variant::parse("D9.0.0"), Variant::parse("9.0.0"));
    for other in ["X9.0.0", "D", "DD9.0.0", "d9.0.0", "D8.5.0"] {
        assert_eq!(Variant::parse(other), Variant::Unknown, "{other}");
    }
}

#[test]
fn scenario_heartbeat_configuration() {
    let hb = |interval_s| Command::Heartbeat { interval_s };
    let f = encode(&hb(60), SeqId::FIRST).unwrap();
    assert!(f.as_bytes().starts_with(b"$SY 60 6 :01^"));
    let f = encode(&hb(30), SeqId::FIRST).unwrap();
    assert!(f.as_bytes().starts_with(b"$SY 30 6 :01^"));
    assert_eq!(
        encode(&hb(0), SeqId::FIRST),
        Err(EncodeError::InvalidArgument)
    );
    assert_eq!(
        encode(&hb(61), SeqId::FIRST),
        Err(EncodeError::InvalidArgument)
    );
    assert_eq!(
        encode(&Command::SetCurrentVolatile(5), SeqId::FIRST),
        Err(EncodeError::InvalidArgument)
    );
    // `$SY 165` is an `InstallerCommand`, tested in the rapi unit tests (design D13).
}

#[test]
fn scenario_heartbeat_pulse() {
    let f = encode(&Command::HeartbeatPulse, seq(0x32)).unwrap();
    assert!(f.as_bytes().starts_with(b"$SY :32^"));
    for body in ["OK 30 6 0 :32", "NK 30 6 2 :34"] {
        let r = reply(&rx(body));
        let h = typed::heartbeat(&r.data).unwrap();
        assert_eq!((h.interval_s, h.fallback_a), (30, 6));
    }
}

#[test]
fn scenario_boot_lock_release_refused() {
    assert_eq!(typed::boot_lock("0"), Ok(typed::BootLock::Released));
    assert_eq!(typed::boot_lock("1"), Ok(typed::BootLock::Refused));
    assert!(typed::boot_lock("2").is_err());
}

#[test]
fn scenario_the_front_button_is_a_normal_feature() {
    for enabled in [false, true] {
        let cmd = Command::SetFeature {
            feature: Feature::ButtonEnable,
            enabled,
        };
        assert!(encode(&cmd, SeqId::FIRST).is_ok());
    }
}

#[test]
fn scenario_out_of_range_heartbeat_interval() {
    for interval_s in [0u8, 61] {
        assert_eq!(
            encode(&Command::Heartbeat { interval_s }, SeqId::FIRST),
            Err(EncodeError::InvalidArgument)
        );
    }
}

#[test]
fn lcd_text_with_framing_characters_is_rejected() {
    for bad in ["a$b", "a^b", "a*b", "a\tb", "a\u{e9}", ""] {
        let c = Command::lcd_print(0, 0, bad).unwrap();
        assert_eq!(
            encode(&c, SeqId::FIRST),
            Err(EncodeError::InvalidArgument),
            "{bad:?}"
        );
    }
}

fn lcd_print(x: u8, y: u8, text: &str) -> Result<Frame, EncodeError> {
    encode(&Command::lcd_print(x, y, text).unwrap(), seq(0x2A))
}

/// The bytes between `$` and the checksum.
fn body_of(frame: &Frame) -> &str {
    let text = core::str::from_utf8(frame.as_bytes()).unwrap();
    text.strip_prefix('$').unwrap().rsplit_once('^').unwrap().0
}

/// Change `m4-controller-display`, D6: the 5 spaces that a frame has room for (F4), anywhere.
#[test]
fn scenario_blanks() {
    let frame = lcd_print(11, 0, "     ").unwrap();
    assert_eq!(body_of(&frame), "FP 11 0       :2A");
    assert_eq!(body_of(&frame).split(' ').count(), 10);
    for text in [" a  b  c", "Ready     ", "  16 A", "     a", "a "] {
        let frame = lcd_print(0, 1, text).unwrap();
        assert_eq!(body_of(&frame), format!("FP 0 1 {text} :2A"));
    }
}

/// The guard of the encoder counts every space, whoever writes the text (F20).
#[test]
fn scenario_sixth_space() {
    for text in ["      ", "a      b", "a b c d e f g", " a b c d e "] {
        let refused = lcd_print(0, 0, text);
        assert_eq!(refused, Err(EncodeError::InvalidArgument), "{text:?}");
    }
}

#[test]
fn scenario_time_of_day() {
    let frame = lcd_print(0, 1, "Starts 22:00").unwrap();
    assert_eq!(body_of(&frame), "FP 0 1 Starts 22:00 :2A");
    let last = lcd_print(0, 1, "at :30").unwrap();
    assert_eq!(body_of(&last), "FP 0 1 at :30 :2A");
}

#[test]
fn who_writes_the_display_and_its_colour() {
    let encoded = |c| encode(&c, seq(0x2A)).map(|f| body_of(&f).to_owned());
    let own = encoded(Command::LcdByController(true));
    assert_eq!(own.as_deref(), Ok("F0 1 :2A"));
    let nova = encoded(Command::LcdByController(false));
    assert_eq!(nova.as_deref(), Ok("F0 0 :2A"));
    for colour in 0..=7 {
        let expected = format!("FB {colour} :2A");
        assert_eq!(encoded(Command::LcdBacklight(colour)), Ok(expected));
    }
    let refused = encoded(Command::LcdBacklight(8));
    assert_eq!(refused, Err(EncodeError::InvalidArgument));
}

#[test]
fn scenario_extra_trailing_fields_are_ignored() {
    // OpenEVSE_Emulator answers $GG with 4 fields; the real controller sends 2.
    let m = typed::meter("0 240000 1 0").unwrap();
    assert_eq!((m.current_ma, m.voltage_mv), (0, 240000));
    assert_eq!(typed::meter("16000 240000").unwrap().current_ma, 16000);
    // A missing or malformed known field still fails.
    assert!(typed::meter("16000").is_err());
    assert!(typed::meter("x 240000").is_err());
}

#[test]
fn lcd_text_longer_than_the_lcd_line_is_an_invalid_argument() {
    assert!(Command::lcd_print(0, 0, "abcdefghijklmnop").is_ok());
    assert_eq!(
        Command::lcd_print(0, 0, "abcdefghijklmnopq"),
        Err(EncodeError::InvalidArgument)
    );
}

#[test]
fn reply_status_after_leading_spaces_is_decoded() {
    let r = reply(&rx(" OK 16 :01"));
    assert_eq!(
        (r.kind, r.data.as_str(), r.seq),
        (ReplyKind::Ok, "16", Some(seq(1)))
    );
}

#[test]
fn signed_fields_reject_a_plus_sign() {
    assert!(typed::meter("+16000 240000").is_err());
    assert!(typed::meter("16000 +240000").is_err());
    assert_eq!(typed::meter("-1 -1").unwrap().current_ma, -1);
}

/// `$GA`, two signed 16-bit numbers (change `m3-controller-installer-tools`, D6).
#[test]
fn scenario_calibration() {
    for (data, expected) in [
        ("220 0", Some((220, 0))),
        ("221 -135", Some((221, -135))),
        ("-32768 32767", Some((-32_768, 32_767))),
        ("32768 0", None),
        ("0 -32769", None),
        ("220", None),
        ("", None),
        ("x 0", None),
    ] {
        let read = typed::calibration(data).ok();
        assert_eq!(read.map(|c| (c.scale, c.offset_ma)), expected, "{data:?}");
    }
}
