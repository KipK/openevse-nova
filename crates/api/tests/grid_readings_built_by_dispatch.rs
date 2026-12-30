//! Structural check for spec "Only the shared input hand-off builds grid readings" (change
//! `m2-grid-voltage`, task 2.2, D5, invariant S1; HTTP reports since `m3-http-inputs`, whose one
//! entrance to it is checked in `mqtt_never_acts.rs`).
//!
//! A grid reading is built, re-timed or marked retained only in `crates/api/src/mqtt/dispatch.rs`
//! (the MQTT and HTTP hand-off) and `crates/evse-core/src/measurement.rs` (the type itself). Every other
//! `.rs` file under `crates/*/src/` and `firmware/esp32/src/` must not contain, once comments are
//! stripped:
//! - the path segments `::live` and `::retained` (so `use ...::RawReading as R; R::live(..)` and
//!   `use RawReading::{live}` fail too; a method call `.live(` is not a path and stays allowed);
//! - the identifier `with_time_floor`, anywhere.
//!
//! An inline `#[cfg(test)]` module in a scanned file is scanned too, to keep the rule simple: the
//! selector's own tests live in `crates/evse-core/tests/`, which is not scanned.
//!
//! Not scanned: `build.rs` files, `tools/`, `spikes/`, files pulled in by `include!` or `#[path]`
//! from outside the scope, and paths built by macros. None builds a reading today; a consumer
//! added there is a review matter.

mod scan;

use scan::{root, strip_comments};
use std::fs;
use std::path::{Path, PathBuf};

/// Files allowed to build readings, relative to the workspace root.
const EXEMPT: &[&str] = &[
    "crates/api/src/mqtt/dispatch.rs",
    "crates/evse-core/src/measurement.rs",
];

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// `(line number, what)` of every forbidden path segment or identifier in the code of `src`.
fn violations(src: &str) -> Vec<(usize, String)> {
    let code = strip_comments(src);
    let b = code.as_bytes();
    let line_of = |at: usize| b[..at].iter().filter(|&&c| c == b'\n').count() + 1;
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !is_ident_byte(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && is_ident_byte(b[i]) {
            i += 1;
        }
        let name = &code[start..i];
        if name == "with_time_floor" {
            out.push((line_of(start), name.to_owned()));
        }
        // `name` followed by `::` is a path prefix: look at the segment(s) after it.
        let mut j = i;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if !code[j..].starts_with("::") {
            continue;
        }
        j += 2;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        // One segment, or a `{ a, b::c }` group (a use tree): every identifier inside counts.
        let end = if b.get(j) == Some(&b'{') {
            let mut depth = 0;
            let mut k = j;
            while k < b.len() {
                match b[k] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            k.min(b.len())
        } else {
            let mut k = j;
            while k < b.len() && is_ident_byte(b[k]) {
                k += 1;
            }
            k
        };
        for seg in code[j..end].split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if seg == "live" || seg == "retained" {
                out.push((line_of(j), format!("::{seg}")));
            }
        }
    }
    out
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn sources(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for krate in fs::read_dir(root.join("crates")).unwrap() {
        collect(&krate.unwrap().path().join("src"), &mut out);
    }
    collect(&root.join("firmware/esp32/src"), &mut out);
    out.sort();
    out
}

#[test]
fn scenario_a_consumer_builds_a_reading() {
    let root = root();
    let files = sources(&root);
    assert!(
        files.len() >= 50,
        "sources not found: {} files",
        files.len()
    );
    for exempt in EXEMPT {
        assert!(
            files.contains(&root.join(exempt)),
            "exempt file moved: {exempt}"
        );
    }
    let mut found = Vec::new();
    for path in &files {
        let rel = path.strip_prefix(&root).unwrap().to_str().unwrap();
        if EXEMPT.contains(&rel) {
            continue;
        }
        let src = fs::read_to_string(path).unwrap_or_else(|e| panic!("{rel}: {e}"));
        for (line, what) in violations(&src) {
            found.push(format!("{rel}:{line}: `{what}`"));
        }
    }
    assert!(
        found.is_empty(),
        "only api::mqtt::dispatch and evse-core measurement.rs may build a grid reading \
         (`::live`, `::retained`, `with_time_floor`):\n{}",
        found.join("\n")
    );
}

/// `m3-vehicle-data` D1, in the control loop, which no host test runs: the meter follows `meter_rev`,
/// which a store of the vehicle topics leaves alone, and the car follows `rev`, which every store
/// moves. With `meter_rev` a live value of the old topic would reach a limit after the store.
#[test]
fn each_consumer_follows_its_own_revision() {
    let control = fs::read_to_string(root().join("firmware/esp32/src/control.rs")).unwrap();
    let code = strip_comments(&control);
    for (call, first) in [
        ("observe_grid(", "snapshot.meter_rev,"),
        ("observe_vehicle(", "snapshot.rev,"),
    ] {
        let calls: Vec<&str> = code.split(call).skip(1).collect();
        assert_eq!(calls.len(), 1, "{call}");
        assert!(calls[0].trim_start().starts_with(first), "{call}");
    }
}

#[test]
fn the_scanner_catches_what_it_must_and_only_that() {
    let hit = |code: &str| !violations(code).is_empty();
    for bad in [
        "let r = RawReading::live(v, now);",
        "let r = RawReading::retained(v, now);",
        "use evse_core::measurement::RawReading as R;\nlet r = R::live(v, now);",
        "let r = R :: live(v, now);",
        "let r = evse_core::measurement::RawReading::\n    live(v, now);",
        "use evse_core::measurement::RawReading::{live, retained};",
        "use evse_core::measurement::RawReading::{self, live as l};",
        "let f = RawReading::live;",
        "let r = reading.with_time_floor(now);",
        "with_time_floor(r, now);",
        "#[cfg(test)]\nmod tests {\n    fn t() { let r = RawReading::live(1, 2); }\n}",
        "/* ok */ RawReading::live(v, now);",
    ] {
        assert!(hit(bad), "should fail: {bad}");
    }
    for good in [
        "let l = source.live(now);",
        "let l = x.retained();",
        "match received { Received::Live(r) => r, Received::Retained(r) => r }",
        "// RawReading::live(v, now) and with_time_floor",
        "//! `::retained` is built in dispatch.rs.",
        "/* R::live(v, now) */ let a = 1;",
        "let live = 1; let retained = 2; use a::liveness; use a::retained_at;",
        "let with_time_floors = 1;",
        "use evse_core::measurement::RawReading::{self, Other};",
    ] {
        assert!(!hit(good), "should pass: {good}");
    }
    assert_eq!(
        violations("a\nb\nRawReading::live(1, 2);"),
        [(3, "::live".to_owned())]
    );
}
