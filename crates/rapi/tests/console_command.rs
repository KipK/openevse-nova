//! Scenario tests of the console command parser (change `m1-debug-console`, task 1.1).

use proptest::prelude::*;
use rapi::{ConsoleCommand, ConsoleHint, ConsoleRefusal};

/// The 22 reads of spec "Allowed console commands", written out (independent of the code).
const ALLOWED_READS: [&str; 22] = [
    "G0", "G3", "G4", "G5", "GA", "GC", "GD", "GE", "GF", "GG", "GH", "GI", "GM", "GO", "GP", "GR",
    "GS", "GT", "GU", "GV", "GY", "GZ",
];

fn trim_spaces(mut bytes: &[u8]) -> &[u8] {
    while let [b' ', rest @ ..] = bytes {
        bytes = rest;
    }
    while let [rest @ .., b' '] = bytes {
        bytes = rest;
    }
    bytes
}

fn refusal(input: &str) -> ConsoleRefusal {
    match ConsoleCommand::parse(input.as_bytes()) {
        Err(r) => r,
        Ok(c) => panic!("{input:?} accepted as {c:?}"),
    }
}

/// The encoded body: the canonical text without its `$`.
fn body(cmd: &ConsoleCommand) -> String {
    cmd.canonical()
        .unwrap()
        .strip_prefix('$')
        .unwrap()
        .to_owned()
}

fn accepted(input: &str) -> ConsoleCommand {
    ConsoleCommand::parse(input.as_bytes()).unwrap_or_else(|r| panic!("{input:?}: {r:?}"))
}

const FORBIDDEN: ConsoleRefusal = ConsoleRefusal::Forbidden { hint: None };

#[test]
fn scenario_allow_listed_read_accepted() {
    let cmd = accepted("ge");
    assert!(matches!(&cmd, ConsoleCommand::Read(r) if r.code() == 'E'));
    assert_eq!(body(&cmd).as_str(), "GE");
    assert_eq!(cmd.canonical().unwrap().as_str(), "$GE");
    // Every one of the 22 reads, with and without `$`, either case.
    for code in ALLOWED_READS {
        for text in [
            format!("${code}"),
            code.to_ascii_lowercase(),
            format!(" ${} ", code.to_ascii_lowercase()),
        ] {
            assert_eq!(body(&accepted(&text)), code);
        }
    }
    // No other `$G?` is accepted.
    for c in ('0'..='9').chain('A'..='Z') {
        let code = format!("G{c}");
        if !ALLOWED_READS.contains(&code.as_str()) {
            assert_eq!(refusal(&code), ConsoleRefusal::Unsupported, "{code}");
        }
    }
    // Reads take no argument and `$G1` is not in the list.
    assert_eq!(refusal("$GE 1"), ConsoleRefusal::Invalid);
    assert_eq!(refusal("$G1"), ConsoleRefusal::Unsupported);
}

#[test]
fn scenario_volatile_current_only() {
    let cmd = accepted("$SC 16 V");
    assert_eq!(cmd, ConsoleCommand::SetCurrentVolatile(16));
    assert_eq!(body(&cmd).as_str(), "SC 16 V");
    assert_eq!(body(&accepted("sc 16 v")).as_str(), "SC 16 V");
    // Never `$SC 16` in its place: it is refused, with the volatile form as a hint.
    let r = refusal("$SC 16");
    assert_eq!(
        r,
        ConsoleRefusal::Forbidden {
            hint: Some(ConsoleHint::VolatileCurrent(16))
        }
    );
    assert_eq!(
        ConsoleHint::VolatileCurrent(16).text().as_str(),
        "volatile only: `$SC 16 V`"
    );
    // Below the controller minimum, above a byte, padded or signed: invalid.
    for bad in [
        "$SC 5 V",
        "$SC 256 V",
        "$SC 016 V",
        "$SC +16 V",
        "$SC 16 X",
        "$SC V",
    ] {
        assert_eq!(refusal(bad), ConsoleRefusal::Invalid, "{bad}");
    }
}

#[test]
fn scenario_forbidden_commands() {
    // Spec list, plus the bare `$SK` and `$SY 165` of design D1.
    let listed = [
        "$SC 32 M",
        "$FF D 0",
        "$FF F 0",
        "$FF G 0",
        "$FF R 0",
        "$FF T 0",
        "$FF V 0",
        "$FF O 0",
        "$FF Z 0",
        "$FF P 0",
        "$FF L 0",
        "$FF E 1",
        "$FF E 0",
        "$FF E",
        "$Z0",
        "$SK",
        "$FC",
        "$SY 165",
        "$FO 60",
        "$SA 220 0",
        "$S2 1",
        "$SL 2",
        "$SR 1 0",
    ];
    for entry in listed {
        // Spellings: as written, without `$`, lower case, padded.
        let bare = entry.trim_start_matches('$');
        for spelling in [
            entry.to_owned(),
            bare.to_owned(),
            entry.to_ascii_lowercase(),
            bare.to_ascii_lowercase(),
            format!("  {entry} "),
        ] {
            assert_eq!(refusal(&spelling), FORBIDDEN, "{spelling:?}");
        }
    }
    // `$SC 32` is forbidden with the hint to use `$SC 32 V`, in every spelling.
    let hint = ConsoleRefusal::Forbidden {
        hint: Some(ConsoleHint::VolatileCurrent(32)),
    };
    for spelling in ["$SC 32", "SC 32", "sc 32", " $sc 32  "] {
        assert_eq!(refusal(spelling), hint, "{spelling:?}");
    }
    // No hint when the volatile form would itself be invalid.
    assert_eq!(refusal("$SC 3"), FORBIDDEN);
}

#[test]
fn scenario_link_owned_commands() {
    for entry in [
        "$SY",
        "$SY 30 6",
        "$SV 230000",
        "$SB",
        "$FF B 0",
        "$FF G 1",
        "$F1",
        "$FF B 1",
        "$FF D 1",
        "$FF L 1",
        "sy 30 6",
        "sv 230000",
    ] {
        assert_eq!(refusal(entry), ConsoleRefusal::Managed, "{entry}");
    }
}

#[test]
fn scenario_unmanaged_settings() {
    for entry in [
        "$S0 1",
        "$S1 26 1 1 0 0 0",
        "$S3 4",
        "$S4 1",
        "$S5 1",
        "$SH 10",
        "$SK 0",
        "$SM 1 0",
        "$ST 22 0 6 0",
        "s0 1",
    ] {
        assert_eq!(refusal(entry), ConsoleRefusal::Unmanaged, "{entry}");
    }
    for entry in ["$F0", "$F0 1", "$T0", "$TZ 1", "$XX", "$FF X 1", "$G1"] {
        assert_eq!(refusal(entry), ConsoleRefusal::Unsupported, "{entry}");
    }
}

#[test]
fn scenario_smuggled_frame_refused() {
    for bad in [
        "$GE :01^2B",
        "$GE^2B",
        "$GE*",
        "$GE\r$GS",
        "$GE\n$GS",
        "$GE\r",
        "$GE $GS",
        "$FP 0 0 a  b",
        "$SC  16 V",
        "$SC 16  V",
        "",
        "   ",
        "$",
        "$ GE",
        "$FP 0 0 a$b",
        "$GE\0",
        "$FP 0 0 a:b",
        "$FP 0 0 22:00",
        // 33 bytes
        "$FP 0 0 abcdefghijklmnopqrstuvwxyz",
    ] {
        assert_eq!(refusal(bad), ConsoleRefusal::Invalid, "{bad:?}");
    }
    assert_eq!(
        ConsoleCommand::parse(&[0xFF, 0xFE]),
        Err(ConsoleRefusal::Invalid)
    );
    // Single spaces in `$FP` text are kept as typed.
    let cmd = accepted("$FP 0 1 Hello world");
    assert_eq!(body(&cmd).as_str(), "FP 0 1 Hello world");
    assert_eq!(refusal("$FP 0 1"), ConsoleRefusal::Invalid);
    assert_eq!(
        refusal("$FP 0 1 text that is far too long"),
        ConsoleRefusal::Invalid
    );
}

/// Group 2 finding: a parsed `$FP` whose frame (with ` :SS^XK`) exceeds the controller's 31
/// bytes was accepted by the parser and refused by the link's encoder. Every accepted command
/// now encodes as a whole frame.
#[test]
fn accepted_lcd_print_fits_the_frame() {
    // 16-byte text at `10 1`: body 24 bytes, frame 32 bytes.
    assert_eq!(
        refusal("$FP 10 1 abcdefghijklmnop"),
        ConsoleRefusal::Invalid
    );
    let cmd = accepted("$FP 0 1 abcdefghijklmnop");
    assert!(rapi::encode(
        &rapi::Command::lcd_print(0, 1, "abcdefghijklmnop").unwrap(),
        rapi::SeqId::FIRST
    )
    .is_ok());
    assert_eq!(body(&cmd).as_str(), "FP 0 1 abcdefghijklmnop");
}

/// Change `m4-controller-display`, D6: the texts that only Nova's own screens may have, in a command
/// that did not come from the parser.
#[test]
fn a_console_command_keeps_its_stricter_text() {
    for text in ["a  b", "22:00", " a", "a ", ""] {
        let cmd = ConsoleCommand::LcdPrint {
            x: 0,
            y: 0,
            text: heapless::String::try_from(text).unwrap(),
        };
        assert!(cmd.canonical().is_none(), "{text:?}");
    }
    assert!(ConsoleCommand::LcdBacklight(8).canonical().is_none());
}

/// The controller refuses a frame of more than 10 tokens: `FP x y`, the words and ` :SS`.
#[test]
fn lcd_text_is_limited_to_six_words() {
    let six = accepted("$FP 0 0 a b c d e f");
    assert_eq!(body(&six), "FP 0 0 a b c d e f");
    assert_eq!(refusal("$FP 0 0 a b c d e f g"), ConsoleRefusal::Invalid);
    // The same limit holds for the normal command set.
    let encodes = |text: &str| {
        let cmd = rapi::Command::lcd_print(0, 0, text).unwrap();
        rapi::encode(&cmd, rapi::SeqId::FIRST).is_ok()
    };
    assert!(encodes("a b c d e f"));
    assert!(!encodes("a b c d e f g"));
}

#[test]
fn scenario_run_state_and_backlight_wire_forms() {
    for (input, wire) in [
        ("$FS", "FS"),
        ("$FD", "FD"),
        ("$FE", "FE"),
        ("$FR", "FR"),
        ("fb 7", "FB 7"),
        ("$FB 0", "FB 0"),
        ("$FP 3 1 Nova", "FP 3 1 Nova"),
    ] {
        assert_eq!(body(&accepted(input)).as_str(), wire);
    }
    assert_eq!(refusal("$FB 8"), ConsoleRefusal::Invalid);
    assert_eq!(refusal("$FS now"), ConsoleRefusal::Invalid);
}

/// Like `scenario_normal_commands`: a new variant fails to compile until it is listed
/// here with the wire form it must encode to.
#[test]
fn exhaustive_match_over_console_command() {
    let samples = [
        (accepted("$GS"), "GS"),
        (ConsoleCommand::SetCurrentVolatile(16), "SC 16 V"),
        (ConsoleCommand::Sleep, "FS"),
        (ConsoleCommand::Disable, "FD"),
        (ConsoleCommand::Enable, "FE"),
        (ConsoleCommand::Restart, "FR"),
        (
            ConsoleCommand::LcdPrint {
                x: 0,
                y: 1,
                text: heapless::String::try_from("Nova").unwrap(),
            },
            "FP 0 1 Nova",
        ),
        (ConsoleCommand::LcdBacklight(3), "FB 3"),
    ];
    for (cmd, wire) in &samples {
        match cmd {
            ConsoleCommand::Read(_)
            | ConsoleCommand::SetCurrentVolatile(_)
            | ConsoleCommand::Sleep
            | ConsoleCommand::Disable
            | ConsoleCommand::Enable
            | ConsoleCommand::Restart
            | ConsoleCommand::LcdPrint { .. }
            | ConsoleCommand::LcdBacklight(_) => {}
        }
        assert_eq!(body(cmd).as_str(), *wire);
        let wire_body: &str = wire;
        // Round trip: the canonical text parses back to the same command.
        assert_eq!(
            accepted(cmd.canonical().unwrap().as_str()),
            *cmd,
            "{wire_body}"
        );
        // No persistent `$SC` among the encodings.
        assert!(!wire.starts_with("SC") || wire.ends_with(" V"), "{wire}");
    }
}

proptest! {
    /// Spec "Any input is safe": no panic on arbitrary bytes; `Ok` only for an allowed
    /// command whose encoding equals the typed text apart from case and `$`.
    #[test]
    fn scenario_any_input_is_safe(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
        check_input(&bytes);
    }

    /// The same over structured text, so every accepted variant is reached.
    #[test]
    fn scenario_any_input_is_safe_structured(bytes in structured_input()) {
        check_input(&bytes);
    }
}

const CATALOGUE: &[&str] = &[
    "GE", "GS", "GC", "G1", "FS", "FD", "FE", "FR", "SC", "FB", "FP", "FF", "SY", "SV", "SB", "F1",
    "SK", "FC", "Z0", "FO", "SA", "S2", "SL", "SR", "S0", "S1", "S3", "S4", "S5", "SH", "SM", "ST",
    "F0", "T0", "XX",
];

fn arg() -> impl Strategy<Value = String> {
    prop_oneof![
        (0u16..=300).prop_map(|n| n.to_string()),
        (0u16..=300).prop_map(|n| format!("0{n}")),
        proptest::sample::select(vec!["V", "v", "M", "X", "E", "165", "hello", "Hi"])
            .prop_map(str::to_owned),
    ]
}

fn flip_case(text: String, mask: u8) -> String {
    text.chars()
        .enumerate()
        .map(|(i, c)| {
            if mask >> (i % 8) & 1 == 1 {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
        .collect()
}

/// A command word from the whole catalogue or a template aimed at one variant, in random
/// case, with optional `$`, one or two spaces between tokens and an injected bad byte.
fn structured_input() -> impl Strategy<Value = Vec<u8>> {
    let tokens = prop_oneof![
        // Any catalogue command with random arguments.
        (
            proptest::sample::select(CATALOGUE),
            proptest::collection::vec(arg(), 0..4)
        )
            .prop_map(|(c, args)| std::iter::once(c.to_owned())
                .chain(args)
                .collect::<Vec<_>>()),
        // A command that takes no argument: a read or a run-state command.
        proptest::sample::select(vec!["GE", "GS", "GC", "GV", "GZ", "FS", "FD", "FE", "FR"])
            .prop_map(|c| vec![c.to_owned()]),
        // `$SC n V`
        (0u16..=300, proptest::sample::select(vec!["V", "v", "M"])).prop_map(|(n, f)| vec![
            "SC".to_owned(),
            n.to_string(),
            f.to_owned()
        ]),
        // `$FB n`
        (0u16..=9).prop_map(|n| vec!["FB".to_owned(), n.to_string()]),
        // `$FP x y words`
        (
            0u16..=3,
            0u16..=3,
            proptest::collection::vec("[A-Za-z0-9]{1,5}", 1..9)
        )
            .prop_map(|(x, y, words)| {
                let mut t = vec!["FP".to_owned(), x.to_string(), y.to_string()];
                t.extend(words);
                t
            }),
    ];
    (
        tokens,
        any::<u8>(),
        any::<bool>(),
        proptest::collection::vec(
            proptest::sample::select(vec![" ", " ", " ", " ", "  "]),
            4..5,
        ),
        proptest::option::weighted(
            0.15,
            (
                any::<u8>(),
                proptest::sample::select(vec![b':', b'^', b'*', b'\r', b'\n', b'$']),
            ),
        ),
    )
        .prop_map(|(tokens, mask, dollar, seps, inject)| {
            let mut text = String::from(if dollar { "$" } else { "" });
            for (i, token) in tokens.into_iter().enumerate() {
                if i > 0 {
                    text.push_str(seps[(i - 1) % seps.len()]);
                }
                text.push_str(&if i == 0 {
                    flip_case(token, mask)
                } else {
                    token
                });
            }
            let mut bytes = text.into_bytes();
            if let Some((at, byte)) = inject {
                let at = at as usize % (bytes.len() + 1);
                bytes.insert(at, byte);
            }
            bytes
        })
}

/// The structured generator must reach every allowed variant, or the oracles prove little.
#[test]
fn structured_generator_reaches_every_variant() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let strategy = structured_input();
    let mut counts = [0usize; 8];
    for _ in 0..4000 {
        let bytes = strategy.new_tree(&mut runner).unwrap().current();
        let slot = match ConsoleCommand::parse(&bytes) {
            Ok(ConsoleCommand::Read(_)) => 0,
            Ok(ConsoleCommand::SetCurrentVolatile(_)) => 1,
            Ok(ConsoleCommand::Sleep) => 2,
            Ok(ConsoleCommand::Disable) => 3,
            Ok(ConsoleCommand::Enable) => 4,
            Ok(ConsoleCommand::Restart) => 5,
            Ok(ConsoleCommand::LcdPrint { .. }) => 6,
            Ok(ConsoleCommand::LcdBacklight(_)) => 7,
            Err(_) => continue,
        };
        counts[slot] += 1;
    }
    for (variant, n) in counts.iter().enumerate() {
        assert!(
            *n >= 40,
            "variant {variant} accepted only {n} times: {counts:?}"
        );
    }
}

fn check_input(bytes: &[u8]) {
    let Ok(cmd) = ConsoleCommand::parse(bytes) else {
        return;
    };
    let wire = body(&cmd);
    let typed = trim_spaces(bytes);
    let typed = typed.strip_prefix(b"$").unwrap_or(typed);
    assert!(
        typed.eq_ignore_ascii_case(wire.as_bytes()),
        "typed {typed:?} encodes {wire}"
    );
    // Only listed shapes: reads, volatile `$SC`, the run-state commands, `$FP`, `$FB`.
    let w = wire.as_str();
    assert!(
        matches!(w, "FS" | "FD" | "FE" | "FR")
            || ALLOWED_READS.contains(&w)
            || (w.starts_with("SC ") && w.ends_with(" V"))
            || fb_shape(w)
            || fp_shape(w),
        "{w}"
    );
    // Re-parsing the canonical text is the identity.
    assert_eq!(
        ConsoleCommand::parse(cmd.canonical().unwrap().as_bytes()),
        Ok(cmd)
    );
}

/// `FB ` and one digit 0..=7.
fn fb_shape(w: &str) -> bool {
    matches!(w.strip_prefix("FB "), Some(c) if c.len() == 1 && matches!(c.as_bytes()[0], b'0'..=b'7'))
}

/// `FP x y text`: byte-sized x and y, text of 1..=16 printable bytes in at most 6 words.
fn fp_shape(w: &str) -> bool {
    let mut parts = w.splitn(4, ' ');
    let (Some("FP"), Some(x), Some(y), Some(text)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    x.parse::<u8>().is_ok()
        && y.parse::<u8>().is_ok()
        && (1..=16).contains(&text.len())
        && text.split(' ').count() <= 6
        && text.split(' ').all(|word| !word.is_empty())
}
