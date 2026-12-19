//! Structural check for spec "MQTT never acts on the charger" (change `m2-mqtt-client`, task 5.8, F9).
//!
//! Messages received over MQTT may only update the readings and the MQTT status. This reads
//! `firmware/esp32/src/mqtt.rs` and every file of `crates/api/src/mqtt/` and fails on any
//! identifier that would let them act on the charger:
//! - the command queue (`queue`) and the `SLOTS` mutators `submit`, `submit_exclusive`, `latch`,
//!   `run`, `accept_erase` (names in `crates/api/src/queue.rs`, `installer.rs`);
//! - the settings write path: `ToConfig` and `with_config` (`mqtt.rs` reads settings through the
//!   read-only `read_config`);
//! - RAPI: `rapi`.
//!
//! Matching rules:
//! - Comments (`//`, `///`, `//!`, `/* */`) are stripped first: prose such as "Nothing here
//!   queues a command" must stay possible. String and char literals are kept, so a forbidden
//!   name hidden in a literal still fails (conservative; none are needed there).
//! - What is left is split into identifiers. An exact name (`submit`, `with_config`, ...) must
//!   match a whole identifier. `queue`, `rapi` and `ToConfig` also match as a word of an
//!   identifier (split on `_` and lower-to-upper case changes): `RapiLink`, `rapi_frame`,
//!   `command_queue`, `IntoToConfig` fail, but `rapid` and `unqueued` do not.
//! - Exactly one code line is allowed, as an exact `(file, line)` pair: `use crate::queue::Slots;`
//!   in `resource.rs`. `PUT installer/mqtt` runs under the installer grant and asks
//!   `installer::resetting(config, slots)` whether a reset is in progress; it only reads. The
//!   `Slots` type is allowed there, its mutators are not.

use std::fs;
use std::path::{Path, PathBuf};

const EXACT: &[&str] = &[
    "submit",
    "submit_exclusive",
    "latch",
    "run",
    "accept_erase",
    "with_config",
];
const WORDS: &[&str] = &["queue", "rapi"];

/// `(file name, trimmed code line)` pairs that are allowed through.
const ALLOWED: &[(&str, &str)] = &[("resource.rs", "use crate::queue::Slots;")];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The source with comments replaced by spaces (newlines kept, so line numbers hold).
fn strip_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            let mut depth = 0;
            while i < b.len() {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if b[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            }
        } else if b[i] == b'"' {
            // A string literal: copy it whole, `//` inside is not a comment.
            out.push('"');
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' && i + 1 < b.len() {
                    out.push(b[i] as char);
                    i += 1;
                }
                out.push(b[i] as char);
                i += 1;
            }
            if i < b.len() {
                out.push('"');
                i += 1;
            }
        } else {
            let start = i;
            i += 1;
            while i < b.len() && (b[i] & 0xC0) == 0x80 {
                i += 1;
            }
            out.push_str(&src[start..i]);
        }
    }
    out
}

/// Words of an identifier: split on `_` and on a lower-to-upper case change, lowercased.
fn words(ident: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in ident.chars() {
        if (c == '_' || (c.is_uppercase() && prev_lower)) && !cur.is_empty() {
            out.push(core::mem::take(&mut cur).to_lowercase());
        }
        if c != '_' {
            cur.push(c);
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
    }
    if !cur.is_empty() {
        out.push(cur.to_lowercase());
    }
    out
}

fn forbidden(ident: &str) -> bool {
    if EXACT.contains(&ident) || ident.contains("ToConfig") {
        return true;
    }
    words(ident).iter().any(|w| WORDS.contains(&w.as_str()))
}

/// `(line number, identifier)` of every forbidden identifier in the code of `src`.
fn violations(file: &str, src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (n, line) in strip_comments(src).lines().enumerate() {
        if ALLOWED.contains(&(file, line.trim())) {
            continue;
        }
        for ident in line.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if !ident.is_empty() && forbidden(ident) {
                out.push((n + 1, ident.to_owned()));
            }
        }
    }
    out
}

fn files() -> Vec<PathBuf> {
    let root = root();
    let mut out = vec![root.join("firmware/esp32/src/mqtt.rs")];
    let dir = root.join("crates/api/src/mqtt");
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out.sort();
    assert!(out.len() >= 5, "mqtt sources not found: {out:?}");
    out
}

#[test]
fn scenario_message_on_a_measurement_topic_cannot_act_on_the_charger() {
    let mut found = Vec::new();
    for path in files() {
        let src = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let name = path.file_name().unwrap().to_str().unwrap();
        for (line, ident) in violations(name, &src) {
            found.push(format!("{}:{line}: `{ident}`", path.display()));
        }
    }
    assert!(
        found.is_empty(),
        "MQTT code must not reach the queue, the SLOTS mutators, ToConfig, rapi or with_config:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_scanner_catches_what_it_must_and_only_that() {
    let hit = |code: &str| !violations("x.rs", code).is_empty();
    for bad in [
        "SLOTS.submit(cmd, now);",
        "SLOTS.submit_exclusive(c);",
        "SLOTS.latch();",
        "slots.run(a, b);",
        "order.accept_erase();",
        "with_config(|c| c.x());",
        "use crate::queue::Slots;",
        "let _ = RapiLink::new();",
        "fn send_rapi_frame() {}",
        "let q: CommandQueue;",
        "impl ToConfig for X {}",
        "let s = \"rapi\"; // string literals count",
        "/* ok */ SLOTS.submit(a);",
    ] {
        assert!(hit(bad), "should fail: {bad}");
    }
    for good in [
        "// SLOTS.submit(a); queue rapi",
        "//! Nothing here queues a command or sends RAPI.",
        "/* submit\n run */ let a = 1;",
        "/* /* nested submit */ */ let a = 1;",
        "let rapid = 1; let unqueued = 2; let relatch = 3;",
        "read_config(|c| c.mqtt());",
        "let url = \"http://x\"; let a = 1;",
        "let submitted = 1; let runtime = 2; let run_session = 3;",
    ] {
        assert!(!hit(good), "should pass: {good}");
    }
    // The one allowed line is allowed in its own file only.
    assert!(violations("resource.rs", "    use crate::queue::Slots;").is_empty());
    assert!(!violations("dispatch.rs", "use crate::queue::Slots;").is_empty());
}
