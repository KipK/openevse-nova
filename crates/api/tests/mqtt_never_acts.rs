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
//!   in `resource.rs`. `PUT installer/mqtt` and `PUT installer/measurements` run under the installer grant and ask
//!   `installer::resetting(config, slots)` whether a reset is in progress; it only reads. The
//!   `Slots` type is allowed there, its mutators are not.
//!
//! Firmware items (final safety review, S2): every `crate::` path in `firmware/esp32/src/mqtt.rs`,
//! `use` trees included, must be in [`FIRMWARE_ALLOWED`], and `super::` is refused. That shuts out
//! the firmware's other statics and tasks (`CONFIG`, the appliers and wakers, `restart`,
//! `storage`, `flash`, `ota`) without naming each one. `net` and `rng` are allowed whole: the
//! station socket and the jitter source, neither of which reaches the charger.

mod scan;

use scan::{crate_paths, root, strip_comments, words};
use std::fs;
use std::path::PathBuf;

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

/// `crate::` paths `firmware/esp32/src/mqtt.rs` may name (`module` alone allows the whole module).
const FIRMWARE_ALLOWED: &[&str] = &[
    "config_task::read_config",
    "heap::free",
    "http::HEAP_FLOOR_BYTES",
    "http::state_context",
    "http::try_box_with",
    "http::try_buffer",
    "net",
    "rng",
    "shared::MQTT_READINGS",
    "shared::published_state",
    "sntp::unix_s",
    "wifi::station_rssi_dbm",
];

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

fn firmware_allowed(path: &str) -> bool {
    FIRMWARE_ALLOWED.contains(&path)
        || ["net", "rng"]
            .iter()
            .any(|m| path.strip_prefix(m).is_some_and(|r| r.starts_with("::")))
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

#[test]
fn the_mqtt_task_names_only_allowed_firmware_items() {
    let path = root().join("firmware/esp32/src/mqtt.rs");
    let src = fs::read_to_string(&path).unwrap();
    let paths = crate_paths(&src);
    assert!(paths.len() >= 5, "no crate:: paths found: {paths:?}");
    let bad: Vec<_> = paths.iter().filter(|p| !firmware_allowed(p)).collect();
    assert!(
        bad.is_empty(),
        "{} names firmware items outside FIRMWARE_ALLOWED: {bad:?}",
        path.display()
    );
}

#[test]
fn the_firmware_path_scanner_reads_use_trees() {
    let p = |code: &str| crate_paths(code);
    assert_eq!(
        p("use crate::http::{try_box_with, try_buffer};"),
        ["http::try_box_with", "http::try_buffer"]
    );
    assert_eq!(
        p("use crate::rng::{self, Purpose as P};"),
        ["rng", "rng::Purpose"]
    );
    assert_eq!(p("let f = crate::heap::free();"), ["heap::free"]);
    assert_eq!(
        p("use crate::{net, shared::{SNAPSHOT}};"),
        ["net", "shared::SNAPSHOT"]
    );
    assert_eq!(p("// crate::restart::request();"), Vec::<String>::new());
    assert_eq!(p("super::x();"), ["super::"]);
    for bad in [
        "crate::restart::request();",
        "use crate::config_task::CONFIG;",
        "use crate::{storage, net};",
        "use crate::shared::{SNAPSHOT, CORE1_WAKE};",
        "super::ota::begin();",
    ] {
        assert!(
            crate_paths(bad).iter().any(|x| !firmware_allowed(x)),
            "should fail: {bad}"
        );
    }
    for good in [
        "use crate::net;",
        "net::station_address(s);",
        "use crate::rng::{self, Purpose};",
    ] {
        assert!(
            crate_paths(good).iter().all(|x| firmware_allowed(x)),
            "should pass: {good}"
        );
    }
}
