//! Replays every `tests/golden/**/*.rapi` file at the workspace root.
//!
//! Format: `#` comments; `#! expect=<kind>` annotates the next record; records are
//! `<ms> <dir> <bytes>` with `>` Nova->EVSE and `<` EVSE->Nova, bytes escaped with
//! `\r \n \\ \xHH`. Kinds: ok nk at ab an wf junk corrupt unchecked (for `<` records; `corrupt` also on a `>` record that has a deliberately
//! wrong checksum, `unchecked` on one without) and
//! `refused` (for `>` records): the command must map to our `Command` AND `encode` must
//! return Err, proving Nova refuses to send it. Without `refused`, a refusal fails.
use rapi::typed::Variant;
use rapi::*;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Expect {
    Default,
    Ok,
    Nk,
    At,
    Ab,
    An,
    Wf,
    Junk,
    Corrupt,
    Unchecked,
    Refused,
}

struct Record {
    line_no: usize,
    expect: Expect,
    to_evse: bool,
    bytes: Vec<u8>,
}

fn unescape(s: &str, at: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        match b.get(i + 1) {
            Some(b'r') => out.push(b'\r'),
            Some(b'n') => out.push(b'\n'),
            Some(b'\\') => out.push(b'\\'),
            Some(b'x') => {
                let hex = s
                    .get(i + 2..i + 4)
                    .unwrap_or_else(|| panic!("{at}: short \\x"));
                out.push(
                    u8::from_str_radix(hex, 16).unwrap_or_else(|_| panic!("{at}: bad \\x{hex}")),
                );
                i += 2;
            }
            other => panic!("{at}: bad escape {other:?}"),
        }
        i += 2;
    }
    out
}

fn parse_expect(kind: &str, at: &str) -> Expect {
    match kind {
        "ok" => Expect::Ok,
        "nk" => Expect::Nk,
        "at" => Expect::At,
        "ab" => Expect::Ab,
        "an" => Expect::An,
        "wf" => Expect::Wf,
        "junk" => Expect::Junk,
        "corrupt" => Expect::Corrupt,
        "unchecked" => Expect::Unchecked,
        "refused" => Expect::Refused,
        other => panic!("{at}: unknown expect kind {other:?}"),
    }
}

fn parse_file(path: &Path) -> Vec<Record> {
    let text = fs::read_to_string(path).unwrap();
    let mut records = Vec::new();
    let mut pending = Expect::Default;
    for (idx, raw) in text.lines().enumerate() {
        let at = format!("{}:{}", path.display(), idx + 1);
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("#!") {
            let kind = rest
                .trim()
                .strip_prefix("expect=")
                .unwrap_or_else(|| panic!("{at}: bad annotation"));
            pending = parse_expect(kind.trim(), &at);
            continue;
        }
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, ' ');
        let ms = parts.next().unwrap();
        assert!(ms.parse::<u64>().is_ok(), "{at}: bad ms {ms:?}");
        let to_evse = match parts.next() {
            Some(">") => true,
            Some("<") => false,
            other => panic!("{at}: bad direction {other:?}"),
        };
        let bytes = unescape(parts.next().unwrap_or(""), &at);
        records.push(Record {
            line_no: idx + 1,
            expect: std::mem::replace(&mut pending, Expect::Default),
            to_evse,
            bytes,
        });
    }
    records
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x == "rapi") {
            out.push(p);
        }
    }
}

fn check_inbound(at: &str, rec: &Record) {
    let mut reader = LineReader::new();
    let lines: Vec<Vec<u8>> = rec
        .bytes
        .iter()
        .filter_map(|&b| reader.push(b).map(<[u8]>::to_vec))
        .collect();
    if rec.expect == Expect::Junk {
        assert!(lines.is_empty(), "{at}: junk produced lines {lines:?}");
        return;
    }
    assert_eq!(
        lines.len(),
        1,
        "{at}: expected exactly one line, got {lines:?}"
    );
    let decoded = decode(&lines[0]).unwrap_or_else(|e| panic!("{at}: decode error {e:?}"));
    let ok = match (rec.expect, &decoded) {
        (Expect::Corrupt, Inbound::Corrupt) | (Expect::Unchecked, Inbound::Unchecked) => true,
        (Expect::Ok, Inbound::Reply(r)) => r.kind == ReplyKind::Ok,
        (Expect::Nk, Inbound::Reply(r)) => r.kind == ReplyKind::Nk,
        (Expect::At, Inbound::Event(Event::State(_)))
        | (Expect::Ab, Inbound::Event(Event::Boot(_)))
        | (Expect::An, Inbound::Event(Event::Button { .. }))
        | (Expect::Wf, Inbound::Event(Event::Wifi { .. })) => true,
        (Expect::Default, Inbound::Reply(_) | Inbound::Event(_)) => true,
        _ => false,
    };
    assert!(ok, "{at}: expected {:?}, decoded {decoded:?}", rec.expect);
    if let Inbound::Event(Event::Boot(b)) = &decoded {
        assert_ne!(
            Variant::parse(&b.version),
            Variant::Unknown,
            "{at}: unparseable version {}",
            b.version
        );
    }
}

/// Map a Nova->EVSE command (tokens without `$` and `:SS`) to our enum, when representable.
fn command_from_tokens(t: &[&str]) -> Option<Command> {
    Some(match t {
        ["GV"] => Command::GetVersion,
        ["GS"] => Command::GetState,
        ["GC"] => Command::GetCurrentRange,
        ["GE"] => Command::GetSettings,
        ["GF"] => Command::GetFaultCounters,
        ["GG"] => Command::GetMeter,
        ["GU"] => Command::GetEnergy,
        ["GP"] => Command::GetTemperatures,
        ["GY"] => Command::GetHeartbeat,
        ["SC", n, "V"] => Command::SetCurrentVolatile(n.parse().ok()?),
        ["FS"] => Command::Sleep,
        ["FE"] => Command::Enable,
        ["FD"] => Command::Disable,
        ["SB"] => Command::ClearBootLock,
        ["SV", mv] => Command::SetVoltage(mv.parse().ok()?),
        // `$SY 165` is an `InstallerCommand`; its golden frame is checked in the unit tests.
        ["SY", "165"] => return None,
        ["SY"] => Command::HeartbeatPulse,
        ["SY", i, a] if *a == "6" => Command::Heartbeat {
            interval_s: i.parse().ok()?,
        },
        // Other fallbacks are not representable: the fallback is fixed at 6 A.
        ["SY", _, _] => return None,
        ["FP", x, y, text @ ..] if !text.is_empty() => {
            Command::lcd_print(x.parse().ok()?, y.parse().ok()?, &text.join(" ")).ok()?
        }
        ["FF", letter, v @ ("0" | "1")] => {
            let feature = match *letter {
                "B" => Feature::ButtonEnable,
                "L" => Feature::BootLock,
                "P" => Feature::PpAutoAmpacity,
                "D" => Feature::DiodeCheck,
                "F" => Feature::GfiSelfTest,
                "G" => Feature::GroundCheck,
                "R" => Feature::StuckRelayCheck,
                "T" => Feature::TempCheck,
                "V" => Feature::VentRequired,
                "O" => Feature::OverCurrentCheck,
                "Z" => Feature::ZeroCrossingRelay,
                _ => return None,
            };
            Command::SetFeature {
                feature,
                enabled: *v == "1",
            }
        }
        _ => return None,
    })
}

fn check_outbound(at: &str, rec: &Record) {
    let bytes = &rec.bytes;
    assert_eq!(bytes.last(), Some(&b'\r'), "{at}: command must end with CR");
    let line = &bytes[..bytes.len() - 1];
    assert!(
        line.first() == Some(&b'$'),
        "{at}: command must start with $"
    );
    if rec.expect == Expect::Unchecked {
        // Checksum-less command the controller tolerates; Nova never sends it.
        assert!(!line.contains(&b'^'), "{at}: expected no checksum");
        return;
    }
    let caret = line
        .iter()
        .rposition(|&b| b == b'^')
        .unwrap_or_else(|| panic!("{at}: no checksum"));
    let expected = format!("{:02X}", checksum(&line[..caret]));
    let sum_ok = line[caret + 1..].eq_ignore_ascii_case(expected.as_bytes());
    if rec.expect == Expect::Corrupt {
        // Deliberately corrupted command (controller must answer a seq-less $NK).
        assert!(!sum_ok, "{at}: expected a bad checksum");
        return;
    }
    assert!(sum_ok, "{at}: bad checksum, expected {expected}");

    let body = std::str::from_utf8(&line[1..caret]).unwrap_or_else(|_| panic!("{at}: non-utf8"));
    let mut tokens: Vec<&str> = body.split(' ').collect();
    let seq_tok = tokens
        .pop()
        .filter(|t| t.starts_with(':'))
        .unwrap_or_else(|| panic!("{at}: :SS must be last token"));
    let seq = u8::from_str_radix(&seq_tok[1..], 16)
        .ok()
        .filter(|_| seq_tok.len() == 3)
        .and_then(SeqId::new);
    let seq = seq.unwrap_or_else(|| panic!("{at}: bad sequence id {seq_tok}"));

    let cmd = command_from_tokens(&tokens);
    if rec.expect == Expect::Refused {
        let cmd = cmd.unwrap_or_else(|| panic!("{at}: refused record is not representable"));
        assert!(
            encode(&cmd, seq).is_err(),
            "{at}: encoder accepted {cmd:?}, expected refusal"
        );
    } else if let Some(cmd) = cmd {
        let frame =
            encode(&cmd, seq).unwrap_or_else(|e| panic!("{at}: encoder refused {cmd:?}: {e:?}"));
        assert_eq!(
            frame.as_bytes(),
            bytes.as_slice(),
            "{at}: encoder output differs for {cmd:?}"
        );
    }
}

#[test]
fn golden_replay() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut files = Vec::new();
    collect(&root, &mut files);
    files.sort();
    assert!(
        !files.is_empty(),
        "no golden files under {}",
        root.display()
    );
    let mut total = 0;
    for file in &files {
        for rec in parse_file(file) {
            let at = format!("{}:{}", file.display(), rec.line_no);
            if rec.to_evse {
                check_outbound(&at, &rec);
            } else {
                check_inbound(&at, &rec);
            }
            total += 1;
        }
    }
    assert!(total > 0, "golden files contain no records");
}
