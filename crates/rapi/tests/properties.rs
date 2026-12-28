use proptest::prelude::*;
use rapi::*;

fn all_commands() -> impl Strategy<Value = Command> {
    let features = prop::sample::select(vec![
        Feature::ButtonEnable,
        Feature::BootLock,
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
        Just(Command::GetCalibration),
        Just(Command::GetMeter),
        Just(Command::GetEnergy),
        Just(Command::GetTemperatures),
        Just(Command::GetHeartbeat),
        Just(Command::Sleep),
        Just(Command::Enable),
        Just(Command::Disable),
        Just(Command::ClearBootLock),
        any::<u8>().prop_map(Command::SetCurrentVolatile),
        any::<u32>().prop_map(Command::SetVoltage),
        Just(Command::HeartbeatPulse),
        any::<u8>().prop_map(|interval_s| Command::Heartbeat { interval_s }),
        (features, any::<bool>())
            .prop_map(|(feature, enabled)| Command::SetFeature { feature, enabled }),
        any::<bool>().prop_map(Command::LcdByController),
        any::<u8>().prop_map(Command::LcdBacklight),
        (
            any::<u8>(),
            any::<u8>(),
            prop_oneof!["[ -~]{0,20}", "[ a:]{0,16}"]
        )
            .prop_filter_map("too long", |(x, y, t)| {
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
        // SC <n> M, SC without V (persistent), SY 165: installer commands only.
        prop_assert!(!(t[0] == "SY" && t.get(1) == Some(&"165")), "{t:?}");
        prop_assert!(!(t[0] == "SC" && t.get(2) != Some(&"V")), "{t:?}");
        // Of the $FF letters, the front button only.
        prop_assert!(t[0] != "FF" || t[1] == "B", "{t:?}");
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
            let _ = rapi::typed::calibration(&r.data);
            let _ = rapi::typed::temperatures(&r.data);
            let _ = rapi::typed::heartbeat(&r.data);
            let _ = rapi::typed::version(&r.data);
            let _ = rapi::typed::current_result(&r);
        }
        let _ = decode(body.as_bytes());
    }

    /// Whatever bytes a full buffer refuses or a receive error loses, the lines that come out of
    /// `RxGate` + `LineReader` and that `decode` checks (a valid `^XK`) are lines the controller
    /// sent, never a head of one joined to the tail of another (the XOR checksum would accept some
    /// of those). Without loss every line arrives.
    #[test]
    fn rx_gate_never_splices_lines(
        bodies in prop::collection::vec("[ -#%-\\]_-~]{0,30}", 1..12),
        chunks in prop::collection::vec(1usize..20, 1..40),
        rooms in prop::collection::vec(prop_oneof![4 => Just(usize::MAX), 1 => 0usize..8], 1..40),
        // Per chunk: bytes a receive error loses at its start (then `cut`), usually none.
        errors in prop::collection::vec(prop_oneof![6 => Just(0usize), 1 => 1usize..20], 1..40),
    ) {
        let sent: Vec<Vec<u8>> = bodies
            .iter()
            .map(|b| {
                let mut line = format!("${b}").into_bytes();
                let sum = checksum(&line);
                line.extend_from_slice(format!("^{sum:02X}").as_bytes());
                line
            })
            .collect();
        let stream: Vec<u8> = sent.iter().flat_map(|l| l.iter().copied().chain(*b"\r")).collect();
        let mut lossless = true;

        let mut gate = RxGate::new();
        let mut out = Vec::new();
        let mut calls = 0usize;
        let mut rest = &stream[..];
        for (i, &size) in chunks.iter().cycle().enumerate() {
            if rest.is_empty() {
                break;
            }
            let n = size.min(rest.len());
            let lost = errors[i % errors.len()].min(n);
            if lost > 0 {
                lossless = false;
                gate.cut();
            }
            gate.forward(&rest[lost..n], |b: &[u8]| {
                let room = rooms[calls % rooms.len()];
                calls += 1;
                let taken = b.len().min(room);
                lossless &= taken == b.len();
                out.extend_from_slice(&b[..taken]);
                taken
            });
            rest = &rest[n..];
        }

        let mut reader = LineReader::new();
        let mut received = Vec::new();
        for &byte in &out {
            if let Some(line) = reader.push(byte) {
                if !matches!(decode(line), Ok(Inbound::Unchecked | Inbound::Corrupt)) {
                    prop_assert!(sent.contains(&line.to_vec()), "spliced line {:?}", String::from_utf8_lossy(line));
                    received.push(line.to_vec());
                }
            }
        }
        if lossless {
            prop_assert_eq!(received, sent);
        }
    }

    /// Sequence ids never hit zero.
    #[test]
    fn seq_next_never_zero(s in 1u8..=255) {
        prop_assert_ne!(SeqId::new(s).unwrap().next().get(), 0);
    }
}
