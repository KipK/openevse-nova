//! Structural check for spec "MQTT never acts on the charger", as `m3-mqtt-discovery` changed it (task
//! 3.3; first made for `m2-mqtt-client`, task 5.8, F9). It reads the sources, comments stripped.
//!
//! A message received over MQTT may update a reading or the MQTT status, or become an `Admitted`
//! command. So:
//! 1. **No other effect.** `firmware/esp32/src/mqtt.rs` and every file of `crates/api/src/mqtt/` name
//!    none of [`EXACT`] and [`WORDS`]: the `SLOTS` mutators, the command queue, RAPI, the settings
//!    write path. String literals count. The lines of [`ALLOWED`] are let through, each in its file.
//! 2. **One module makes commands.** Only `command.rs` names a `Command`, or anything of the
//!    admission; `mqtt.rs` names the admission, not a `Command`. A message on a measurement topic
//!    goes through `dispatch.rs`, where neither can appear.
//! 3. **One way out of `mqtt.rs`**, [`SUBMIT`]: the `submit` of the command path, once, right after
//!    the parts of the `Admitted` command are taken, and with no `.await` since the admission, which
//!    read the stored revision (INV6). `Admitted` has private fields: only `Commands::admit` makes one.
//!    What the admission relies on is there: the session starts it once, [`START`], with the option of
//!    the settings it runs on and the one revision read before them; a message has the retain flag of
//!    the client library, [`RETAINED`]. And `command_path::submit` takes its slot before any `.await`.
//! 4. **Nothing else is in reach of `mqtt.rs`**: its `crate::`, `api::` and `evse_core::` paths are in
//!    [`FIRMWARE_ALLOWED`], [`API_ALLOWED`] and [`EVSE_CORE_ALLOWED`]; `super::`, `self::` and `mod` are
//!    refused, so nothing hides in a module of its own. `net`, `rng`, `tls` and `broker_certificate` are
//!    allowed whole: the station socket, the jitter source, the encrypted connection and the certificate
//!    it trusts. `http::state_context`, which HTTP uses too, reads the settings through a shared
//!    reference.
//!
//! 5. **A report over HTTP** (`m3-http-inputs`) goes the same way: rules 1 and 2 hold for its decoder,
//!    `crates/api/src/input_report.rs`, and for `firmware/esp32/src/report_path.rs`, whose `crate::` paths
//!    are in [`REPORT_ALLOWED`]. Neither has an `async` or an `.await`, so what the checks of a report
//!    found still holds when its readings are stored; `commit_report` has one call, [`COMMIT`], in no
//!    other file; and the answer is rendered before it, so that nothing can fail after. The token is
//!    hashed and the body parsed before the lock of the config manager is taken, and `http.rs` takes the
//!    revisions of the settings once, before the body.
//!
//! 6. **A token retired in the flash is retired in the memory** before anything else runs on core 0
//!    (`m3-http-inputs` D4): `write_due` of `config_task.rs` has no `.await` from the completion of a
//!    store to its delivery, nor has `deliver`.
//!
//! In 1, an [`EXACT`] name must match a whole identifier; a [`WORDS`] name also matches a word of one
//! (split on `_` and on a lower-to-upper case change): `RapiLink`, `command_queue` fail, `rapid` and
//! `unqueued` do not.

mod scan;

use scan::{crate_paths, paths_under, root, strip_comments, words};
use std::fs;

const EXACT: &[&str] = &[
    "submit",
    "submit_exclusive",
    "latch",
    "run",
    "accept_erase",
    "with_config",
];
const WORDS: &[&str] = &["queue", "rapi"];
/// What makes or admits a command.
const ADMISSION: &[&str] = &["command", "Commands", "Admission", "Admitted", "into_parts"];

/// `(file name, trimmed code line)` pairs that are allowed through.
const ALLOWED: &[(&str, &str)] = &[
    // `PUT installer/mqtt` and `installer/measurements` ask `installer::resetting(config, slots)`
    // whether a reset is in progress: it only reads.
    ("resource.rs", "use crate::queue::Slots;"),
    // So does a report.
    ("input_report.rs", "use crate::queue::Slots;"),
    // The refusal of a command above the rate, the one of a full queue: `busy`.
    ("command.rs", "self.refuse(sent, Some(Outcome::QueueFull));"),
    ("mod.rs", "pub mod command;"),
    // The names of two entities of Home Assistant (`m3-mqtt-discovery` D3): text shown to the user.
    (
        "discovery.rs",
        "\"temporary_limit_command\" \"Temporary limit command\":",
    ),
    (
        "discovery.rs",
        "\"command_refused\" \"Command refused\": Event, Plain, Always, \"command_refused\";",
    ),
    ("mqtt.rs", SUBMIT[2]),
];

/// The only way of a command out of `mqtt.rs`: these lines, with nothing between them.
const SUBMIT: [&str; 3] = [
    "Admission::Submit(admitted) => {",
    "let (command, sent) = admitted.into_parts();",
    "let outcome = command_path::submit(command).await;",
];

/// How a session starts the admission.
const START: &str = "kept.commands.start_session(rev, s.accept_commands);";
/// The only revision between `attempt` and [`START`].
const REVISION: &str = "let rev = MQTT_READINGS.rev();";
const RETAINED: &str = "retained: msg.retained(),";

/// `crate::` paths `firmware/esp32/src/mqtt.rs` may name (`module` alone allows the whole module).
const FIRMWARE_ALLOWED: &[&str] = &[
    "NOVA_VERSION",
    // The stored certificate, read by the `config` task: it asks, and writes nothing.
    "broker_certificate",
    "command_path",
    "config_task::read_config",
    // The word of its own attempts, beside the note, which it cannot reach.
    "handover_note::attempt_word",
    "handover_note::mark_attempt",
    "heap::free",
    "http::HEAP_FLOOR_BYTES",
    "http::split_version",
    "http::state_context",
    "http::try_box_with",
    "http::try_buffer",
    "net",
    "ota::HEAP_RESERVE_HELD_BYTES",
    // The lock type of its own statics: it holds no state.
    "raw_lock::CriticalSectionRawMutex",
    // Whether a restart is under way: it only reads.
    "restart::requested",
    "rng",
    "shared::MQTT_READINGS",
    "shared::published_session_limit",
    "shared::published_state",
    "sntp::unix_s",
    "storage::base_mac",
    "tls",
    "wifi::station_rssi_dbm",
];
/// `api::route` is not one: it makes a `Command` from an HTTP request.
const API_ALLOWED: &[&str] = &["error::ApiError", "mqtt"];
const EVSE_CORE_ALLOWED: &[&str] = &["measurement::Quantity"];

/// `crate::` paths `firmware/esp32/src/report_path.rs` may name.
const REPORT_ALLOWED: &[&str] = &[
    "config_task::read_config",
    "shared::MQTT_READINGS",
    "shared::SLOTS",
];
/// The only call that stores a report.
const COMMIT: &str = "if !cells.commit_report(&token, group, admitted, &list, now_ms) {";

fn forbidden(file: &str, ident: &str) -> bool {
    EXACT.contains(&ident)
        || ident.contains("ToConfig")
        || words(ident).iter().any(|w| WORDS.contains(&w.as_str()))
        || (file != "command.rs" && ident == "Command")
        || (!["command.rs", "mqtt.rs"].contains(&file) && ADMISSION.contains(&ident))
}

/// `(line number, identifier)` of every forbidden identifier in the code of `src`.
fn violations(file: &str, src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (n, line) in strip_comments(src).lines().enumerate() {
        if ALLOWED.contains(&(file, line.trim())) {
            continue;
        }
        for ident in line.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if !ident.is_empty() && forbidden(file, ident) {
                out.push((n + 1, ident.to_owned()));
            }
        }
    }
    out
}

/// `path` is one of `allowed`, or inside a module that `allowed` names whole.
fn is_allowed(allowed: &[&str], path: &str) -> bool {
    allowed.iter().any(|a| {
        path == *a
            || (!a.contains("::") && path.strip_prefix(a).is_some_and(|r| r.starts_with("::")))
    })
}

/// The paths that `mqtt.rs` may not name.
fn out_of_reach(src: &str) -> Vec<String> {
    let bad = |paths: Vec<String>, allowed| {
        paths
            .into_iter()
            .filter(move |path| !is_allowed(allowed, path))
    };
    let is_mod = |line: &str| {
        line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|ident| ident == "mod")
    };
    let modules = strip_comments(src).lines().any(is_mod);
    bad(crate_paths(src), FIRMWARE_ALLOWED)
        .chain(bad(paths_under(src, "api::"), API_ALLOWED))
        .chain(bad(paths_under(src, "evse_core::"), EVSE_CORE_ALLOWED))
        .chain(paths_under(src, "self::"))
        .chain(modules.then(|| "mod".to_owned()))
        .collect()
}

/// Rule 3 on the source of `mqtt.rs`, but for the command path.
fn submits_only_what_was_admitted(src: &str) -> Result<(), String> {
    let code = strip_comments(src);
    let lines: Vec<&str> = code
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let once = |what: &str| {
        let mut at = (0..lines.len()).filter(|i| lines[*i].contains(what));
        match (at.next(), at.next()) {
            (Some(at), None) => Ok(at),
            found => Err(format!("`{what}` is not there exactly once: {found:?}")),
        }
    };
    let admit = once(".admit(")?;
    let submit = once("command_path::")?;
    once("into_parts")?;
    if submit < admit + 2 || lines[submit - 2..=submit] != SUBMIT {
        return Err(format!("not the lines of SUBMIT: {}", lines[submit]));
    }
    let between = |l: &&&str| l.contains(".await") || l.contains("fn ");
    if let Some(line) = lines[admit..submit].iter().find(between) {
        return Err(format!("between the admission and the submit: {line}"));
    }
    if lines[once(RETAINED)?] != RETAINED {
        return Err("not the retain flag of the message".to_owned());
    }
    let start = once("start_session(")?;
    if lines[start] != START {
        return Err(format!("not the line START: {}", lines[start]));
    }
    // The settings of the session are read after its revision, which is read once.
    let attempt = once("async fn attempt(")?;
    let settings = once("c.mqtt().clone()")?;
    let revisions: Vec<usize> = (attempt..start)
        .filter(|i| lines[*i].contains(".rev()"))
        .collect();
    match revisions[..] {
        [at] if at < settings && lines[at] == REVISION => Ok(()),
        _ => Err(format!(
            "not one revision before the settings: {revisions:?}"
        )),
    }
}

/// `command_path::submit` takes the slot, then waits: what the admission checked still holds.
fn takes_its_slot_before_any_await(src: &str) -> bool {
    let code = strip_comments(src);
    let (Some(body), Some(slot)) = (
        code.find("pub async fn submit("),
        code.find("SLOTS.submit("),
    ) else {
        return false;
    };
    code.matches("SLOTS.submit(").count() == 1
        && body < slot
        && !code[body..slot].contains(".await")
}

/// Rule 5 on the sources of `input_report.rs` and `report_path.rs`.
fn a_report_is_stored_as_it_was_checked(decoder: &str, glue: &str) -> Result<(), String> {
    for (file, src) in [("input_report.rs", decoder), ("report_path.rs", glue)] {
        let found = violations(file, src);
        if !found.is_empty() {
            return Err(format!("{file}: {found:?}"));
        }
        let code = strip_comments(src);
        let mut idents = code.split(|c: char| !(c.is_alphanumeric() || c == '_'));
        if let Some(word) = idents.find(|w| ["async", "await", "block_on"].contains(w)) {
            return Err(format!("{file}: {word}"));
        }
    }
    let code = strip_comments(decoder);
    let commits = code.lines().filter(|l| l.contains("commit_report"));
    if !commits.map(str::trim).eq([COMMIT]) {
        return Err(format!("not once the line {COMMIT}"));
    }
    let outside: Vec<String> = (crate_paths(glue).into_iter())
        .filter(|path| !is_allowed(REPORT_ALLOWED, path))
        .collect();
    if !outside.is_empty() {
        return Err(format!("out of reach: {outside:?}"));
    }
    let code = strip_comments(glue);
    let steps = [
        "render_accepted(",
        "report.read(",
        "read_config(",
        "::accept(",
    ];
    if !in_this_order(&code, &steps) {
        return Err(format!("not once each and in this order: {steps:?}"));
    }
    Ok(())
}

/// Whether `code` has each of `steps` once, in this order.
fn in_this_order(code: &str, steps: &[&str]) -> bool {
    let once = steps.iter().all(|step| code.matches(step).count() == 1);
    once && steps.iter().map(|step| code.find(step)).is_sorted()
}

/// Rule 5 on the source of `http.rs`: a store of the settings while the body arrives is seen.
fn takes_the_revisions_before_the_body(src: &str) -> bool {
    in_this_order(
        &strip_comments(src),
        &[
            "let admitted = MQTT_READINGS.revisions();",
            "read_body(&mut body_connection).await",
            "self.answer(routed, request.authorization, arrived_ms, admitted, buf)",
        ],
    )
}

/// Rule 6 on the source of `config_task.rs`, for its two stores: of a record, and of the broker
/// certificate, whose completion `certificate_step` returns to `write_due`.
fn delivers_at_once(src: &str) -> bool {
    const DELIVER: &str = "\nfn deliver(completion: Completion) {";
    const CERTIFICATE: &str =
        "if let Some(c) = certificate_step(map.as_mut(), certificate, op).await {
                    deliver(c);";
    let code = strip_comments(src);
    let once = ["c.done(", "c.done_certificate(", CERTIFICATE, DELIVER]
        .iter()
        .all(|part| code.matches(part).count() == 1);
    let runs_through = |from: &str, to: &str| {
        let (_, rest) = code.split_once(from).unwrap();
        let (part, _) = rest.split_once(to).unwrap();
        !part.contains(".await") && !part.contains("block_on")
    };
    once && code.matches(" deliver(c)").count() == 2
        && runs_through("c.done(", " deliver(c)")
        && runs_through("c.done_certificate(", "\n}\n")
        && runs_through(DELIVER, "\n}\n")
}

fn decoder() -> String {
    fs::read_to_string(root().join("crates/api/src/input_report.rs")).unwrap()
}

fn glue() -> String {
    fs::read_to_string(root().join("firmware/esp32/src/report_path.rs")).unwrap()
}

/// Every `.rs` file of the sources of the crates and of the firmware that names `commit_report`.
fn files_that_commit() -> Vec<String> {
    let mut folders = vec![root().join("firmware/esp32/src")];
    let crates = fs::read_dir(root().join("crates")).unwrap();
    folders.extend(crates.map(|entry| entry.unwrap().path().join("src")));
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs")
                && strip_comments(&fs::read_to_string(&path).unwrap()).contains("commit_report")
            {
                files.push(path.file_name().unwrap().to_str().unwrap().to_owned());
            }
        }
    }
    files.sort();
    files
}

fn firmware(file: &str) -> String {
    fs::read_to_string(root().join("firmware/esp32/src").join(file)).unwrap()
}

fn command_path() -> String {
    fs::read_to_string(root().join("firmware/esp32/src/command_path.rs")).unwrap()
}

/// `(file name, source)` of `mqtt.rs` and of every file of `api::mqtt`.
fn sources() -> Vec<(String, String)> {
    let root = root();
    let mut paths = vec![root.join("firmware/esp32/src/mqtt.rs")];
    for entry in fs::read_dir(root.join("crates/api/src/mqtt")).unwrap() {
        paths.push(entry.unwrap().path());
    }
    let sources: Vec<_> = paths
        .iter()
        .map(|path| {
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            (name, fs::read_to_string(path).unwrap())
        })
        .collect();
    assert!(sources.len() >= 7, "mqtt sources not found: {paths:?}");
    sources
}

fn source(file: &str) -> String {
    let (_, src) = sources()
        .into_iter()
        .find(|(name, _)| name == file)
        .unwrap();
    src
}

/// `src` with `planted` put before the only `at`.
fn plant(src: &str, at: &str, planted: &str) -> String {
    assert_eq!(src.matches(at).count(), 1, "{at}");
    src.replace(at, &format!("{planted}{at}"))
}

#[test]
fn scenario_message_on_a_measurement_topic_cannot_act_on_the_charger() {
    for (file, src) in sources() {
        let found = violations(&file, &src);
        assert!(found.is_empty(), "{file}: {found:?}");
    }
}

#[test]
fn the_mqtt_task_submits_only_what_was_admitted() {
    assert_eq!(submits_only_what_was_admitted(&source("mqtt.rs")), Ok(()));
    assert!(takes_its_slot_before_any_await(&command_path()));
}

#[test]
fn the_mqtt_task_reaches_only_allowed_items() {
    let src = source("mqtt.rs");
    assert!(crate_paths(&src).len() >= 10 && paths_under(&src, "api::").len() >= 10);
    assert_eq!(out_of_reach(&src), Vec::<String>::new());
}

/// `m3-http-inputs` I2 and I5.
#[test]
fn a_report_over_http_only_stores_its_readings() {
    let checked = a_report_is_stored_as_it_was_checked(&decoder(), &glue());
    assert_eq!(checked, Ok(()));
    assert_eq!(files_that_commit(), ["dispatch.rs", "input_report.rs"]);
    assert!(takes_the_revisions_before_the_body(&firmware("http.rs")));
}

/// `m3-http-inputs` I4: no report between the store of a new token, or of a revocation, and its effect.
#[test]
fn a_stored_completion_is_delivered_at_once() {
    assert!(delivers_at_once(&firmware("config_task.rs")));
}

/// The state document is read for the MQTT task as for HTTP: nothing in it can store a setting.
#[test]
fn the_state_context_only_reads() {
    let read =
        |file: &str| fs::read_to_string(root().join("firmware/esp32/src").join(file)).unwrap();
    let http = strip_comments(&read("http.rs"));
    let start = http.find("fn state_context(").unwrap();
    let body = &http[start..start + http[start..].find("\n}").unwrap()];
    assert_eq!(body.matches("read_config(").count(), 1);
    for word in [
        "with_config",
        "borrow_mut",
        "stage",
        "submit",
        "signal",
        "try_send",
        ".await",
    ] {
        assert!(!body.contains(word), "{word}");
    }
    // `&ConfigManager`: the compiler refuses a store, as the manager has no interior mutability.
    assert!(read("config_task.rs")
        .contains("pub fn read_config<R>(f: impl FnOnce(&ConfigManager) -> R) -> Option<R> {"));
}

/// Each fault that the rules are for, planted in the real source.
#[test]
fn planted_faults_are_caught() {
    let dispatch = source("dispatch.rs");
    for planted in [
        "crate::queue::Slots::new();",
        "command_queue::queue(queued);",
        "let c = Command::Pause;",
        "use super::command::Commands;",
    ] {
        let src = plant(&dispatch, "    let value = if signal {", planted);
        assert!(!violations("dispatch.rs", &src).is_empty(), "{planted}");
    }

    let mqtt = source("mqtt.rs");
    let caught = |src: &str| {
        !violations("mqtt.rs", src).is_empty()
            || !out_of_reach(src).is_empty()
            || submits_only_what_was_admitted(src).is_err()
    };
    assert!(!caught(&mqtt));
    let elsewhere = "        Admission::Settled => {}";
    for planted in [
        // A second way out.
        "command_path::submit(command).await;",
        "let outcome = command_path::submit(command).await;\n",
        "crate::shared::SLOTS.submit(command, now);",
        "crate::command_queue::take();",
        "use crate::command_path as path; path::submit(command).await;",
        "let c = api::route::dispatch(&policy, &request);",
        "let c = evse_core::charger::Command::Resume;",
        "crate::config_task::with_config(|c| c);",
        "crate::restart::request();",
        "super::ota::begin();",
        // Out of the scan.
        "self::other::send();",
        "mod other;",
        "pub(crate) mod other {",
        // The submit in a function apart from the admission.
        "async fn other(admitted: Admitted) {\n",
        "kept.commands.start_session(rev, true);",
    ] {
        let src = plant(&mqtt, elsewhere, planted);
        assert!(caught(&src), "{planted}");
    }
    // A submit that skips `Admitted`.
    for other in ["Command::Pause", "last", "command.clone()"] {
        let src = mqtt.replace("::submit(command)", &format!("::submit({other})"));
        assert!(src != mqtt && caught(&src), "{other}");
    }
    // A wait between the admission and the command path.
    for at in [elsewhere, SUBMIT[1], SUBMIT[2]] {
        assert!(caught(&plant(&mqtt, at, "yield_now().await;\n")), "{at}");
    }
    let path = command_path();
    let src = plant(
        &path,
        "    let Some((pending, queued)) = SLOTS.submit(",
        "yield_now().await;\n",
    );
    assert!(!takes_its_slot_before_any_await(&src));
    // The admission under another revision or option than those of the session, or without them.
    let fresh = format!("{REVISION}\n");
    for at in [START, "    let args = Args {"] {
        assert!(caught(&plant(&mqtt, at, &fresh)), "{at}");
    }
    for (line, other) in [
        (
            START,
            "kept.commands.start_session(MQTT_READINGS.rev(), s.accept_commands);",
        ),
        (START, "kept.commands.start_session(rev, true);"),
        (START, ""),
        (
            "        rev,\n        broker: IpEndpoint",
            "        rev: MQTT_READINGS.rev(),\n        broker: IpEndpoint",
        ),
        (RETAINED, "retained: false,"),
        (
            RETAINED,
            "retained: msg.retained() && inbox.home_assistant,",
        ),
    ] {
        assert_eq!(mqtt.matches(line).count(), 1, "{line}");
        assert!(caught(&mqtt.replace(line, other)), "{other}");
    }

    // What `receive` does with the start of Home Assistant is not a command (4.3).
    let src = plant(
        &mqtt,
        "    let message = Message {",
        "    if msg.topic() == HOME_ASSISTANT_STATUS {\n        \
         inbox.announce = !msg.retained() && msg.payload() == b\"online\";\n        return;\n    }\n",
    );
    assert!(!caught(&src));
}

/// Rule 5: each fault planted in the real sources.
#[test]
fn faults_planted_in_the_reports_are_caught() {
    let (decoder, glue) = (decoder(), glue());
    let caught =
        |decoder: &str, glue: &str| a_report_is_stored_as_it_was_checked(decoder, glue).is_err();
    for planted in [
        "slots.submit(Command::Pause, now_ms);",
        "slots.run(&queued, now_ms, apply);",
        "crate::queue::take();",
        "crate::rapi::send();",
        "with_config(|c| c.stage_input_token_revocation());",
        "yield_now().await;",
        "cells.commit_report(&token, group, admitted, &list, now_ms);",
    ] {
        let src = plant(&decoder, "    if !admitted.same_for(", planted);
        assert!(caught(&src, &glue), "{planted}");
    }
    let src = decoder.replace("pub fn accept(", "pub async fn accept(");
    assert!(src != decoder && caught(&src, &glue));
    for planted in [
        "SLOTS.submit(command, now);",
        "with_config(|c| c.done());",
        "crate::command_path::latch();",
        "crate::restart::request();",
        "crate::shared::CORE1_WAKE.signal(());",
        "super::ota::begin();",
        "embassy_futures::block_on(yield_now());",
    ] {
        let src = plant(&glue, "    let cells = &MQTT_READINGS;", planted);
        assert!(caught(&decoder, &src), "{planted}");
    }
    // The answer rendered once the readings are stored.
    let render =
        "    let reply = input_report::render_accepted(buf).map_err(|_| ApiError::Busy)?;\n";
    let late = plant(&glue.replace(render, ""), "    Ok(reply)", render);
    assert!(caught(&decoder, &late));
    // The hash and the parse under the lock.
    let read = "    let report = report.read(authorization);\n";
    let locked = plant(
        &glue.replace(read, ""),
        "        input_report::accept(",
        read,
    );
    assert!(caught(&decoder, &locked));

    let http = firmware("http.rs");
    let admitted = "        let admitted = MQTT_READINGS.revisions();\n";
    let after = "        let close = path.starts_with(";
    let late = plant(&http.replace(admitted, ""), after, admitted);
    assert!(!takes_the_revisions_before_the_body(&late));
    assert!(!takes_the_revisions_before_the_body(&plant(
        &http, after, admitted
    )));
}

/// Rule 6: each fault planted in the real source.
#[test]
fn faults_planted_in_the_delivery_are_caught() {
    let src = firmware("config_task.rs");
    for at in [
        "                OP_IN_FLIGHT.store(false, Ordering::Release);",
        "        if let Some(c) = completion {\n",
        "    if call && !ok {\n",
        "                    deliver(c);",
        "    INSTALLER_AUTH.lock(|a| {\n        if let Some(auth) = a.borrow_mut().as_mut() {\n            auth.completed(",
    ] {
        let planted = plant(&src, at, "yield_now().await;\n");
        assert!(!delivers_at_once(&planted), "{at}");
    }
    let waits = src.replace("\nfn deliver(", "\nasync fn deliver(");
    assert!(waits != src && !delivers_at_once(&waits));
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
        "fn f(admitted: Admitted) {}",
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
    // An allowed line is allowed in its own file only.
    for (file, line) in ALLOWED {
        assert!(violations(file, &format!("    {line}")).is_empty());
        assert!(!violations("dispatch.rs", line).is_empty(), "{line}");
    }
}

#[test]
fn the_path_scanner_reads_use_trees() {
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
    assert_eq!(
        paths_under("use api::mqtt::{a, b}; my_api::c();", "api::"),
        ["mqtt::a", "mqtt::b"]
    );
    for bad in [
        "crate::restart::request();",
        "use crate::config_task::CONFIG;",
        "use crate::{storage, net};",
        "use crate::shared::{SNAPSHOT, CORE1_WAKE};",
        "super::ota::begin();",
        "self::ota::begin();",
        "mod ota;",
    ] {
        assert!(!out_of_reach(bad).is_empty(), "should fail: {bad}");
    }
    for good in [
        "use crate::net;",
        "net::station_address(s);",
        "use crate::rng::{self, Purpose};",
        "use api::mqtt::publish::Topic;",
    ] {
        assert!(out_of_reach(good).is_empty(), "should pass: {good}");
    }
}
