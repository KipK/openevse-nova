//! When the announcements are published and removed (change `m3-mqtt-discovery`, task 4.2; spec
//! `home-assistant-discovery`), on a simulated clock.

mod discovery_rig;

use api::mqtt::announce::{Announced, Pass, Step, PASS_INTERVAL_MS};
use api::mqtt::discovery::{Component, ENTITIES};
use api::mqtt::dispatch::ReadingCells;
use api::mqtt::publish::{Scheduler, Topic};
use config::VehicleSettings;
use discovery_rig::{device, drain, Unit, MAC, PASS_STEPS};
use evse_core::charger::{ChargeStatus, RfidAccess, VehicleValue};
use evse_core::measurement::{Quantity, RangeUnit};
use proptest::prelude::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// A session of the MQTT task: its pass and its state scheduler, one message at most per step of
/// the clock as the firmware publishes them.
struct Session {
    pass: Pass,
    scheduler: Scheduler,
}

#[derive(Debug, PartialEq)]
enum Sent {
    Config(Step, String),
    State(Topic, String),
}

impl Session {
    fn new(home_assistant: bool, commands: bool) -> Session {
        let mut pass = Pass::new(home_assistant, commands);
        pass.subscriptions_answered();
        Session {
            pass,
            scheduler: Scheduler::new(),
        }
    }

    fn turn(&mut self, announced: &mut Announced, unit: &mut Unit, now_ms: u64) -> Option<Sent> {
        if self.pass.repeat_due(now_ms) {
            self.scheduler.repeat();
        }
        let mut o = unit.observe(now_ms);
        o.current_limit_max_ma = self.pass.current_limit_max_ma();
        let due = self.scheduler.next_due(now_ms, &o);
        // `status` first.
        if due != Some(Topic::Status) {
            if let Some(step) = self.pass.next_step(announced, now_ms, &o, due.is_some()) {
                let mut payload = String::new();
                self.pass.write(step, &device(), &mut payload).unwrap();
                return Some(Sent::Config(step, payload));
            }
        }
        let topic = due?;
        let mut payload = String::new();
        self.scheduler
            .write(topic, now_ms, &o, &mut payload)
            .unwrap();
        Some(Sent::State(topic, payload))
    }

    /// Everything sent in `[from, to)`, one turn every 100 ms.
    fn run_for(
        &mut self,
        announced: &mut Announced,
        unit: &mut Unit,
        from: u64,
        to: u64,
    ) -> Vec<(u64, Sent)> {
        (from..to)
            .step_by(100)
            .filter_map(|now| Some((now, self.turn(announced, unit, now)?)))
            .collect()
    }
}

/// The times at which a pass started: its first step is the empty message or the announcement of
/// `status`.
fn passes(sent: &[(u64, Sent)]) -> Vec<u64> {
    sent.iter()
        .filter(|(_, s)| matches!(s, Sent::Config(step, _) if step.row().key == "status"))
        .map(|(at, _)| *at)
        .collect()
}

fn state_of(sent: &[(u64, Sent)], topic: Topic) -> Vec<(u64, &str)> {
    sent.iter()
        .filter_map(|(at, s)| match s {
            Sent::State(t, payload) if *t == topic => Some((*at, payload.as_str())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_pass_waits_for_the_subscriptions_and_runs_once() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    let mut pass = Pass::new(true, true);
    assert!(drain(&mut pass, &mut announced, &mut unit, 0).is_empty());
    pass.subscriptions_answered();
    let steps = drain(&mut pass, &mut announced, &mut unit, 0);
    assert_eq!(steps.len(), PASS_STEPS);
    // Nothing changed: no other one, ever.
    assert!(drain(&mut pass, &mut announced, &mut unit, 600_000).is_empty());
}

#[test]
fn scenario_home_assistant_restarted() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    let mut session = Session::new(true, false);
    session.run_for(&mut announced, &mut unit, 0, 60_000);

    session.pass.home_assistant_status(b"online", false);
    let sent = session.run_for(&mut announced, &mut unit, 60_000, 90_000);
    assert_eq!(passes(&sent), [60_000]);
    let last_config = sent
        .iter()
        .rposition(|(_, s)| matches!(s, Sent::Config(..)))
        .unwrap();
    // Every value is sent after the pass, and once more 10 s later.
    for topic in [Topic::Status, Topic::CurrentLimitMa, Topic::TotalWh] {
        let after = state_of(&sent[last_config..], topic);
        assert_eq!(after.len(), 2, "{topic:?}: {after:?}");
        assert!(after[1].0 - after[0].0 >= 5_000);
        assert!(after[1].0 < 60_000 + 30_000);
    }
}

#[test]
fn another_payload_on_the_status_topic_starts_nothing() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    let mut session = Session::new(true, false);
    session.run_for(&mut announced, &mut unit, 0, 20_000);
    session.pass.home_assistant_status(b"offline", false);
    let sent = session.run_for(&mut announced, &mut unit, 20_000, 40_000);
    assert_eq!(passes(&sent), [0u64; 0]);
}

#[test]
fn scenario_old_start_message() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    let mut session = Session::new(true, false);
    session.run_for(&mut announced, &mut unit, 0, 20_000);
    session.pass.home_assistant_status(b"online", true);
    let sent = session.run_for(&mut announced, &mut unit, 20_000, 40_000);
    assert_eq!(passes(&sent), [0u64; 0]);
}

#[test]
fn one_pass_per_10_s_and_a_request_waits() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    let mut session = Session::new(true, false);
    let mut sent = Vec::new();
    // Home Assistant restarts in a loop for a minute.
    for now in (0..60_000).step_by(100) {
        session.pass.home_assistant_status(b"online", false);
        sent.extend(
            session
                .turn(&mut announced, &mut unit, now)
                .map(|s| (now, s)),
        );
    }
    let starts = passes(&sent);
    assert_eq!(starts.len(), 6, "{starts:?}");
    assert!(starts.windows(2).all(|w| w[1] - w[0] >= PASS_INTERVAL_MS));

    // The bound holds from one session to the next.
    let mut next = Session::new(true, false);
    let sent = next.run_for(&mut announced, &mut unit, 60_000, 80_000);
    assert!(passes(&sent)[0] >= starts[5] + PASS_INTERVAL_MS);
}

#[test]
fn scenario_installer_maximum_changed() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    let mut session = Session::new(true, true);
    session.run_for(&mut announced, &mut unit, 0, 20_000);
    unit.snapshot.installer_max_ma = 16_000;
    let sent = session.run_for(&mut announced, &mut unit, 20_000, 50_000);
    let max: Vec<_> = sent
        .iter()
        .filter_map(|(at, s)| match s {
            Sent::Config(step, p) if step.message && step.row().key == "current_limit" => Some((
                *at,
                serde_json::from_str::<Value>(p).unwrap()["max"].clone(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(max.len(), 1, "{max:?}");
    assert_eq!(max[0].1, 16);
    assert!(max[0].0 < 50_000);
}

#[test]
fn scenario_installer_maximum_raised() {
    let mut unit = Unit::new(16_000);
    unit.snapshot.state.settings.permanent_ma = 16_000;
    let mut announced = Announced::new();
    let mut session = Session::new(true, true);
    let sent = session.run_for(&mut announced, &mut unit, 0, 20_000);
    // Not before the first announcement of the session.
    let first_value = sent
        .iter()
        .position(|(_, s)| matches!(s, Sent::State(Topic::CurrentLimitMa, _)))
        .unwrap();
    let number = sent
        .iter()
        .position(|(_, s)| {
            matches!(s, Sent::Config(step, _) if step.component == Component::Number
                && step.message && step.row().key == "current_limit")
        })
        .unwrap();
    assert!(number < first_value);

    unit.snapshot.installer_max_ma = 32_000;
    unit.snapshot.state.settings.permanent_ma = 32_000;
    let sent = session.run_for(&mut announced, &mut unit, 20_000, 50_000);
    let value = sent
        .iter()
        .position(|(_, s)| matches!(s, Sent::State(Topic::CurrentLimitMa, p) if p == "32000"))
        .unwrap();
    let announcement = sent
        .iter()
        .position(|(_, s)| matches!(s, Sent::Config(_, p) if p.contains("\"max\":32,")))
        .unwrap();
    assert!(announcement < value, "{announcement} {value}");
}

#[test]
fn the_limit_is_never_held_without_commands_or_without_a_number() {
    for (home_assistant, commands, max) in [
        (false, true, 32_000),
        (true, false, 32_000),
        (true, true, 0),
    ] {
        let mut unit = Unit::new(max);
        let mut announced = Announced::new();
        let mut session = Session::new(home_assistant, commands);
        let sent = session.run_for(&mut announced, &mut unit, 0, 20_000);
        assert!(
            !state_of(&sent, Topic::CurrentLimitMa).is_empty(),
            "{home_assistant} {commands} {max}"
        );
    }
}

#[test]
fn a_pass_takes_one_message_in_two_while_values_are_due() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    let mut session = Session::new(true, false);
    let sent = session.run_for(&mut announced, &mut unit, 0, 5_000);
    // The first round of values, 45 topics, is not out before the 40th message.
    let steps: Vec<bool> = sent[..40]
        .iter()
        .map(|(_, s)| matches!(s, Sent::Config(..)))
        .collect();
    assert!(steps.iter().filter(|step| **step).count() >= 19);
    assert!(!steps.windows(2).any(|w| w[0] && w[1]), "{steps:?}");
}

#[test]
fn scenario_option_off() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    announced.stored(false);
    let mut session = Session::new(false, true);
    session.pass.home_assistant_status(b"online", false);
    let sent = session.run_for(&mut announced, &mut unit, 0, 60_000);
    assert!(sent.iter().all(|(_, s)| matches!(s, Sent::State(..))));
}

#[test]
fn scenario_option_turned_off() {
    let mut unit = Unit::new(32_000);
    unit.options(true, true, true);
    unit.vehicle([true; 4], RangeUnit::Km);
    unit.rfid(RfidAccess::Waiting);
    let mut announced = Announced::new();
    announced.stored(true);
    let mut on = Session::new(true, true);
    let announcements = on.run_for(&mut announced, &mut unit, 0, 20_000);

    announced.stored(false);
    let mut off = Session::new(false, true);
    let sent = off.run_for(&mut announced, &mut unit, 20_000, 60_000);
    let steps: Vec<_> = sent
        .iter()
        .filter_map(|(_, s)| match s {
            Sent::Config(step, payload) => Some((*step, payload.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(steps.len(), PASS_STEPS);
    assert!(steps.iter().all(|(step, p)| !step.message && p.is_empty()));
    let topics = |sent: &[(u64, Sent)], announced: bool| -> BTreeSet<String> {
        sent.iter()
            .filter_map(|(_, s)| match s {
                Sent::Config(step, _) if step.message == announced => {
                    Some(step.topic(MAC).as_str().to_string())
                }
                _ => None,
            })
            .collect()
    };
    let (announced_topics, emptied) = (topics(&announcements, true), topics(&sent, false));
    assert_eq!(announced_topics.len(), ENTITIES.len());
    assert_eq!(emptied.len(), PASS_STEPS);
    assert!(announced_topics.is_subset(&emptied));

    // The pass is complete: the next session publishes nothing.
    let mut later = Session::new(false, true);
    let sent = later.run_for(&mut announced, &mut unit, 60_000, 90_000);
    assert!(sent.iter().all(|(_, s)| matches!(s, Sent::State(..))));
}

#[test]
fn a_removal_cut_short_is_made_again() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    // Stored on in an earlier run, then turned off: no session of this run announced anything.
    announced.stored(true);
    let mut cut = Session::new(false, false);
    let sent = cut.run_for(&mut announced, &mut unit, 0, 2_000);
    assert!(sent.iter().any(|(_, s)| matches!(s, Sent::Config(..))));
    let mut next = Session::new(false, false);
    let sent = next.run_for(&mut announced, &mut unit, 20_000, 60_000);
    let steps = sent
        .iter()
        .filter(|(_, s)| matches!(s, Sent::Config(..)))
        .count();
    assert_eq!(steps, PASS_STEPS);
}

/// The end of a pass, and the repetition 10 s later, delay no answer to a command (`mqtt` spec, "Two
/// limits in a row": 2000 ms, less what the turns of 100 ms here leave out: the wait of a second look
/// and the way to the broker).
#[test]
fn a_limit_set_after_a_pass_is_published_within_1500_ms() {
    for delay in (0..=12_000).step_by(500) {
        let mut unit = Unit::new(32_000);
        let mut announced = Announced::new();
        let mut session = Session::new(true, true);
        let sent = session.run_for(&mut announced, &mut unit, 0, 30_000);
        let last = |s: &(u64, Sent)| matches!(s.1, Sent::Config(..)).then_some(s.0);
        let end = sent.iter().rev().find_map(last).unwrap();

        // The same again, up to the command, with a `status` published just before it.
        let mut unit = Unit::new(32_000);
        let mut announced = Announced::new();
        let mut session = Session::new(true, true);
        let at = end + 100 + delay;
        session.run_for(&mut announced, &mut unit, 0, at - 500);
        unit.snapshot.state.status = ChargeStatus::Charging;
        session.run_for(&mut announced, &mut unit, at - 500, at);
        unit.snapshot.state.settings.permanent_ma = 10_000;
        session.scheduler.free_settings();
        let sent = session.run_for(&mut announced, &mut unit, at, at + 1_500);
        let values = state_of(&sent, Topic::CurrentLimitMa);
        assert!(
            values.iter().any(|(_, v)| *v == "10000"),
            "{delay} ms after the pass: {values:?}"
        );
    }
}

/// The limit is held until its own announcement in the session (INV7), which comes early: a command
/// given while the pass starts is answered at once.
#[test]
fn a_limit_set_as_a_pass_starts_is_published_within_1000_ms() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    let mut session = Session {
        pass: Pass::new(true, true),
        scheduler: Scheduler::new(),
    };
    let sent = session.run_for(&mut announced, &mut unit, 0, 10_000);
    assert_eq!(state_of(&sent, Topic::CurrentLimitMa), []);

    session.pass.subscriptions_answered();
    unit.snapshot.state.settings.permanent_ma = 10_000;
    session.scheduler.free_settings();
    let sent = session.run_for(&mut announced, &mut unit, 10_000, 11_000);
    let values = state_of(&sent, Topic::CurrentLimitMa);
    assert!(matches!(values[..], [(_, "10000")]), "{values:?}");
}

#[test]
fn the_values_are_published_again_twice_after_a_pass() {
    let mut unit = Unit::new(32_000);
    let mut pass = Pass::new(true, false);
    pass.subscriptions_answered();
    let mut announced = Announced::new();
    assert!(!pass.repeat_due(0));
    drain(&mut pass, &mut announced, &mut unit, 1_000);
    assert!(pass.repeat_due(1_000));
    assert!(!pass.repeat_due(10_999));
    assert!(pass.repeat_due(11_000));
    assert!(!pass.repeat_due(60_000));
}

#[test]
fn a_change_during_a_pass_starts_another() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    let mut session = Session::new(true, false);
    let mut sent = session.run_for(&mut announced, &mut unit, 0, 1_000);
    unit.options(false, false, true);
    sent.extend(session.run_for(&mut announced, &mut unit, 1_000, 30_000));
    assert_eq!(passes(&sent).len(), 2);
    let schedule = sent.iter().rev().find_map(|(_, s)| match s {
        Sent::Config(step, _) if step.row().key == "schedule_slots" => Some(step.message),
        _ => None,
    });
    assert_eq!(schedule, Some(true));
}

/// The last thing sent on each announcement topic of the two entities in range, by topic.
fn last_of_the_range(sent: Vec<(u64, Sent)>) -> BTreeMap<String, String> {
    sent.into_iter()
        .filter_map(|(_, s)| match s {
            Sent::Config(step, payload)
                if matches!(step.row().key, "vehicle_range" | "session_limit_range") =>
            {
                Some((step.topic(MAC).as_str().to_string(), payload))
            }
            _ => None,
        })
        .collect()
}

/// The values of the car that have a source under `settings`, as core 1 publishes them.
fn follow(unit: &mut Unit, settings: &VehicleSettings) {
    let cells = ReadingCells::new();
    cells.vehicle_stored(settings);
    unit.ctx.vehicle.sources = cells.snapshot().configured & Quantity::VEHICLE_BITS;
}

fn soc_from(topic: &str, http_inputs: u8) -> VehicleSettings {
    VehicleSettings {
        soc_topic: topic.try_into().unwrap(),
        http_inputs,
        ..VehicleSettings::default()
    }
}

/// The last announcement of each entity of the car, by its key.
fn last_of_the_car(sent: &[(u64, Sent)]) -> BTreeMap<&'static str, &str> {
    sent.iter()
        .filter_map(|(_, s)| match s {
            Sent::Config(step, payload) if !payload.is_empty() => Some((step.row().key, payload)),
            _ => None,
        })
        .filter(|(key, _)| key.starts_with("vehicle_soc") || *key == "session_limit_soc")
        .map(|(key, payload)| (key, payload.as_str()))
        .collect()
}

/// The SOC goes from a topic to HTTP: the same entities, whose value is unknown until a report. Then
/// no source at all: they are removed.
#[test]
fn scenario_the_source_changes() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    follow(&mut unit, &soc_from("car/soc", 0));
    let before = Session::new(true, true).run_for(&mut announced, &mut unit, 0, 20_000);
    let entities = last_of_the_car(&before);
    assert!(entities.keys().eq(&["session_limit_soc", "vehicle_soc"]));

    follow(&mut unit, &soc_from("", 1));
    let after = Session::new(true, true).run_for(&mut announced, &mut unit, 20_000, 40_000);
    assert_eq!(last_of_the_car(&after), entities);
    assert_eq!(state_of(&after, Topic::VehicleSocPct)[0].1, "None");
    assert_eq!(state_of(&after, Topic::SessionLimitSocPct)[0].1, "0");

    follow(&mut unit, &VehicleSettings::default());
    let none = Session::new(true, true).run_for(&mut announced, &mut unit, 40_000, 60_000);
    let removed = |(_, s): &&(u64, Sent)| matches!(s, Sent::Config(step, payload) if payload.is_empty() && step.row().key == "vehicle_soc");
    assert_eq!(none.iter().filter(removed).count(), 1);
    assert!(last_of_the_car(&none).is_empty());
    assert!(state_of(&none, Topic::VehicleSocPct).is_empty());
}

/// Spec `mqtt`: the SOC comes over HTTP, and Nova publishes it as one that came over MQTT.
#[test]
fn scenario_an_http_value_is_published() {
    let mut unit = Unit::new(32_000);
    let mut announced = Announced::new();
    follow(&mut unit, &soc_from("", 1));
    let mut session = Session::new(false, false);
    session.run_for(&mut announced, &mut unit, 0, 20_000);
    unit.ctx.vehicle.status.soc_pct = Some(VehicleValue {
        value: 62,
        received_at_ms: Some(20_000),
    });
    let sent = session.run_for(&mut announced, &mut unit, 20_000, 30_000);
    let told = state_of(&sent, Topic::VehicleSocPct);
    assert_eq!(told[0].1, "62");
}

/// The first pass of the new session may still read the view that core 1 published before the
/// settings were stored: another pass follows, and all is right within 30 s.
fn after_a_store(topics: [bool; 4], unit_after: RangeUnit) -> BTreeMap<String, String> {
    let mut unit = Unit::new(32_000);
    unit.vehicle([true; 4], RangeUnit::Km);
    let mut announced = Announced::new();
    let mut session = Session::new(true, true);
    let before = last_of_the_range(session.run_for(&mut announced, &mut unit, 0, 20_000));
    let told = before.values().filter(|p| p.contains("\"km\"")).count();
    assert_eq!(told, 2, "{before:?}");

    let mut session = Session::new(true, true);
    let mut sent = session.run_for(&mut announced, &mut unit, 20_000, 21_000);
    unit.vehicle(topics, unit_after);
    sent.extend(session.run_for(&mut announced, &mut unit, 21_000, 50_000));
    let after = last_of_the_range(sent);
    // A sensor, and a sensor or a number: the same topics as before, whichever hold a message.
    assert_eq!(after.len(), 3);
    assert!(after.keys().eq(before.keys()));
    after
}

#[test]
fn scenario_topic_removed() {
    let after = after_a_store([true, false, true, true], RangeUnit::Km);
    assert!(after.values().all(String::is_empty), "{after:?}");
}

#[test]
fn scenario_unit_changed() {
    let after = after_a_store([true; 4], RangeUnit::Mi);
    let ids: BTreeSet<String> = after
        .values()
        .filter(|payload| !payload.is_empty())
        .map(|payload| {
            let doc: Value = serde_json::from_str(payload).unwrap();
            assert_eq!(doc["unit_of_meas"], "mi");
            doc["uniq_id"].as_str().unwrap().to_string()
        })
        .collect();
    let expected = ["vehicle_range", "session_limit_range"];
    let expected = expected.map(|key| format!("nova_246f28a1b2c3_{key}"));
    assert_eq!(ids, BTreeSet::from(expected));
}

proptest! {
    /// INV7: a value published on the topic of the current limit, while it is a number, is within
    /// the range last announced in the session. The other numbers have fixed ranges that hold
    /// every value their command accepts (`every_number_has_the_range_and_the_template_of_the_design`).
    #[test]
    fn inv7_the_current_limit_is_within_the_announced_range(
        events in prop::collection::vec(
            (0..200u64, 0..5u8, 6_000..=80_000u32, 6_000..=80_000u32),
            1..30,
        ),
    ) {
        let mut unit = Unit::new(32_000);
        let mut announced = Announced::new();
        let mut session = Session::new(true, true);
        let mut range: Option<f64> = None;
        let mut now = 0;
        for (turns, event, max, limit) in events {
            match event {
                // The installer maximum changes, and the limit is clamped with it.
                0 => unit.snapshot.installer_max_ma = max,
                1 => unit.snapshot.state.settings.permanent_ma = limit,
                2 => session.pass.home_assistant_status(b"online", false),
                3 => {
                    session = Session::new(true, true);
                    range = None;
                }
                _ => {}
            }
            let max = unit.snapshot.installer_max_ma;
            let permanent = &mut unit.snapshot.state.settings.permanent_ma;
            *permanent = (*permanent).min(max);
            for _ in 0..turns {
                now += 100;
                match session.turn(&mut announced, &mut unit, now) {
                    Some(Sent::Config(step, p))
                        if step.message && step.row().key == "current_limit" =>
                    {
                        let doc: Value = serde_json::from_str(&p).unwrap();
                        range = doc["max"].as_f64();
                    }
                    Some(Sent::State(Topic::CurrentLimitMa, p)) if p != "None" => {
                        let amps = p.parse::<f64>().unwrap() / 1000.0;
                        let max = range.expect("a value before the first announcement");
                        prop_assert!((6.0..=max).contains(&amps), "{amps} {max}");
                    }
                    _ => {}
                }
            }
        }
    }
}
