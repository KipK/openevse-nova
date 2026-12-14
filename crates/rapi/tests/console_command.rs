//! Scenario tests of the console command parser (change `m1-debug-console`, task 1.1).

use proptest::prelude::*;
use rapi::{ConsoleCommand, ConsoleHint, ConsoleRefusal};

const READ_CODES: &[u8] = b"0345ACDEFGHIMOPRSTUVYZ";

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
    cmd.canonical().strip_prefix('$').unwrap().to_owned()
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
    assert_eq!(cmd.canonical().as_str(), "$GE");
    // Every one of the 22 reads, with and without `$`, either case.
    for code in READ_CODES {
        let upper = char::from(*code);
        for text in [
            format!("${upper}").replace('$', "$G"),
            format!("G{}", upper.to_ascii_lowercase()),
            format!(" $G{upper} "),
        ] {
            let cmd = accepted(&text);
            assert_eq!(body(&cmd).as_str(), format!("G{upper}"));
        }
    }
    assert_eq!(READ_CODES.len(), 22);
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
        assert_eq!(accepted(cmd.canonical().as_str()), *cmd, "{wire_body}");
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

    /// The same over text built from the command alphabet, so accepted inputs are hit.
    #[test]
    fn scenario_any_input_is_safe_near_valid(
        head in proptest::sample::select(vec![
            "", "$", "$G", "$SC ", "sc ", "$FP ", "$FB ", "$FF ", "$FS", "$FR", "$GE",
        ]),
        tail in "[ $A-Za-z0-9]{0,28}",
    ) {
        check_input(format!("{head}{tail}").as_bytes());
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
            || (w.len() == 2 && w.starts_with('G') && READ_CODES.contains(&w.as_bytes()[1]))
            || (w.starts_with("SC ") && w.ends_with(" V"))
            || w.starts_with("FP ")
            || w.starts_with("FB "),
        "{w}"
    );
    // Re-parsing the canonical text is the identity.
    assert_eq!(ConsoleCommand::parse(cmd.canonical().as_bytes()), Ok(cmd));
}
