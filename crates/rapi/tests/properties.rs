use proptest::prelude::*;
use rapi::*;

fn all_commands() -> impl Strategy<Value = Command> {
    let features = prop::sample::select(vec![
        Feature::ButtonEnable,
        Feature::BootLock,
        Feature::PpAutoAmpacity,
        Feature::DiodeCheck,
        Feature::GfiSelfTest,
        Feature::GroundCheck,
        Feature::StuckRelayCheck,
        Feature::TempCheck,
        Feature::VentRequired,
        Feature::OverCurrentCheck,
        Feature::ZeroCrossingRelay,
    ]);
    prop_oneof![
        Just(Command::GetVersion),
        Just(Command::GetState),
        Just(Command::GetCurrentRange),
        Just(Command::GetSettings),
        Just(Command::GetFaultCounters),
        Just(Command::GetMeter),
        Just(Command::GetEnergy),
        Just(Command::GetTemperatures),
        Just(Command::GetHeartbeat),
        Just(Command::Sleep),
        Just(Command::Enable),
        Just(Command::Disable),
        Just(Command::ClearBootLock),
        Just(Command::HeartbeatAck),
        any::<u8>().prop_map(Command::SetCurrentVolatile),
        any::<u32>().prop_map(Command::SetVoltage),
        Just(Command::HeartbeatPulse),
        any::<u8>().prop_map(|interval_s| Command::Heartbeat { interval_s }),
        (features, any::<bool>())
            .prop_map(|(feature, enabled)| Command::SetFeature { feature, enabled }),
        (any::<u8>(), any::<u8>(), "[ -~]{0,20}").prop_filter_map("too long", |(x, y, t)| {
            Command::lcd_print(x, y, &t).ok()
        }),
    ]
}

/// Frame body (between `$` and ` :SS`) tokens.
fn tokens_of(frame: &Frame) -> Vec<String> {
    let s = core::str::from_utf8(frame.as_bytes()).unwrap();
    let body = &s[1..s.find('^').unwrap()];
    body.split(' ').map(str::to_owned).collect()
}

proptest! {
    /// No constructible normal command may encode to a forbidden frame, and every frame
    /// that is produced respects the AVR limits and carries a correct checksum.
    #[test]
    fn encode_never_yields_forbidden_frames(cmd in all_commands(), s in 1u8..=255) {
        let Ok(frame) = encode(&cmd, SeqId::new(s).unwrap()) else { return Ok(()) };
        let bytes = frame.as_bytes();
        prop_assert!(bytes.len() <= MAX_FRAME_LEN + 1);
        prop_assert_eq!(bytes.last(), Some(&b'\r'));
        let caret = bytes.iter().position(|&b| b == b'^').unwrap();
        let sum = format!("{:02X}", checksum(&bytes[..caret]));
        prop_assert_eq!(&bytes[caret + 1..caret + 3], sum.as_bytes());

        let t = tokens_of(&frame);
        prop_assert!(t.len() <= MAX_FRAME_TOKENS);
        let t: Vec<&str> = t.iter().map(String::as_str).collect();
        // SC <n> M, SC without V (persistent): not producible without `installer`.
        #[cfg(not(feature = "installer"))]
        prop_assert!(!(t[0] == "SC" && t.get(2) != Some(&"V")), "{t:?}");
        // FF <D F G R T V O Z P L> 0 and FF E.
        if t[0] == "FF" {
            prop_assert!(t[1] != "E");
            if "DFGRTVOZPL".contains(t[1]) {
                prop_assert_eq!(t[2], "1");
            }
        }
        // Heartbeat fallback is always 6 A.
        if t[0] == "SY" && t.len() == 3 && t[1] != "165" {
            prop_assert_eq!(t[2], "6");
        }
        // $Z0, $FC, bare $SK.
        prop_assert!(t[0] != "Z0" && t[0] != "FC" && !(t[0] == "SK" && t.len() == 2), "{t:?}");
    }

    /// Any byte stream: reader + decode terminate without panic, line size stays bounded.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..=4096)) {
        let mut reader = LineReader::new();
        for b in bytes {
            if let Some(line) = reader.push(b) {
                prop_assert!(line.len() <= LINE_CAP);
                let _ = decode(line);
            }
        }
    }

    /// Frames that look like real traffic (random printable body, valid checksum) never panic
    /// in decode or in the typed parsers.
    #[test]
    fn decode_and_typed_parsers_total(body in "[ -~]{0,60}") {
        let mut line = format!("${body}").into_bytes();
        let sum = checksum(&line);
        line.extend_from_slice(format!("^{sum:02X}").as_bytes());
        if let Ok(Inbound::Reply(r)) = decode(&line) {
            let _ = rapi::typed::status(&r.data);
            let _ = rapi::typed::meter(&r.data);
            let _ = rapi::typed::energy(&r.data);
            let _ = rapi::typed::current_range(&r.data);
            let _ = rapi::typed::settings(&r.data);
            let _ = rapi::typed::fault_counters(&r.data);
            let _ = rapi::typed::temperatures(&r.data);
            let _ = rapi::typed::heartbeat(&r.data);
            let _ = rapi::typed::version(&r.data);
            let _ = rapi::typed::current_result(&r);
        }
        let _ = decode(body.as_bytes());
    }

    /// Sequence ids never hit zero.
    #[test]
    fn seq_next_never_zero(s in 1u8..=255) {
        prop_assert_ne!(SeqId::new(s).unwrap().next().get(), 0);
    }
}
