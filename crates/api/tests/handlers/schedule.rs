//! `m2-schedule-boost` task 4.2 (spec `local-api`): the schedule resource, mode Scheduled, the
//! Boost commands and what the state reports of both, L1, against a real `Charger`.
use api::auth::Authorized;
use api::error::ApiError;
use api::installer_auth::InstallerAuth;
use api::render::{self, STATE_BUF};
use api::revision::{schedule_digest, RevisionObserver};
use api::route::{Call, Gated};
use api::schedule::{put as put_schedule, render as render_schedule};
use api::state::{state_doc, ScheduleView, Snapshot, SolarView, StateContext};
use config::ConfigManager;
use evse_core::charger::{BoostView, Command, Mode, ScheduleStatus};
use evse_core::schedule::{Change, Schedule, Slot, Slots, Summer, Zone, ZoneName};
use proptest::prelude::*;

use crate::charger_support::house::{option_on, House, Sun};
use crate::charger_support::ChargerHarness;
use crate::commands::{charging, post};
use crate::contract::assert_declared;
use crate::link_support::FakeController;
use crate::samples::{error_exchange, exchange, request, route, sample, Exchange};
use crate::state::{context, get_state};

const SCHEDULE: &str = "/api/v1/schedule";
const BOOST: &str = "/api/v1/commands/boost";
const STOP_BOOST: &str = "/api/v1/commands/stop-boost";
const MODE: &str = "/api/v1/commands/mode";

/// 2027-01-12 18:00 UTC: Tuesday 19:00 in Paris.
const TUESDAY_19H: u64 = 1_799_776_800;

const PARIS: &str = r#"{"name":"Europe/Paris","offset_min":60,"summer":{"offset_min":120,"start":{"month":3,"week":5,"weekday":7,"minute":120},"end":{"month":10,"week":5,"weekday":7,"minute":180}}}"#;

fn paris() -> Zone {
    let change = |month, minute| Change {
        month,
        week: 5,
        weekday: 7,
        minute,
    };
    Zone {
        name: ZoneName::new("Europe/Paris").unwrap(),
        offset_min: 60,
        summer: Some(Summer {
            offset_min: 120,
            start: change(3, 120),
            end: change(10, 180),
        }),
    }
}

fn slot(days: u8, start_minute: u16, end_minute: u16) -> Slot {
    Slot {
        days,
        start_minute,
        end_minute,
    }
}

/// On, in Paris, with one slot.
fn on(one: Slot) -> Schedule {
    Schedule {
        enabled: true,
        slots: Slots::new(&[one]).unwrap(),
        sun_outside: false,
        goal_wh: None,
        random_start_min: 0,
        zone: Some(paris()),
    }
}

/// Every day 22:00 to 06:00.
fn night() -> Schedule {
    on(slot(127, 1320, 360))
}

fn body(enabled: bool, slots: &str, goal: &str, zone: &str) -> String {
    format!(
        r#"{{"enabled":{enabled},"slots":[{slots}],"sun_outside":false,"goal_wh":{goal},"random_start_min":0,"time_zone":{zone}}}"#
    )
}

/// [`body`] with this random start window in place of 0.
fn with_window(body: &str, window: &str) -> String {
    let member = format!(r#""random_start_min":{window},"#);
    body.replace(r#""random_start_min":0,"#, &member)
}

const NIGHT: &str = r#"{"days":127,"start_minute":1320,"end_minute":360}"#;

/// The body, on a unit without a password: Schedule is open there, as by default.
fn opened<'a>(gated: Gated<'a, &'a [u8], Authorized>) -> Result<&'a [u8], ApiError> {
    let unit = ConfigManager::load(&[], [1, 2, 3]);
    InstallerAuth::from_config(&unit).open(gated, None, 0)
}

/// `PUT` as the glue runs it: router, page, `schedule::put` with the published mode, store, answer.
fn put(stored: &mut Schedule, mode: Mode, body: &str, case: &str) -> Exchange {
    let ex = match route(&request("PUT", SCHEDULE, body)) {
        Err(refused) => refused,
        Ok(Call::PutSchedule(gated)) => match opened(gated).and_then(|raw| put_schedule(raw, mode))
        {
            Ok(new) => {
                *stored = new;
                exchange(|b| render_schedule(stored, b))
            }
            Err(e) => error_exchange(e),
        },
        Ok(other) => panic!("not the schedule PUT: {other:?}"),
    };
    assert_declared("PUT", SCHEDULE, &ex);
    sample("Schedule", case, &ex);
    ex
}

fn get(stored: &Schedule, case: &str) -> Exchange {
    let call = route(&request("GET", SCHEDULE, "")).expect("routed");
    assert!(matches!(call, Call::GetSchedule));
    let ex = exchange(|b| render_schedule(stored, b));
    assert_declared("GET", SCHEDULE, &ex);
    sample("Schedule", case, &ex);
    ex
}

#[test]
fn scenario_two_slots() {
    let mut stored = Schedule::default();
    let mut observer = RevisionObserver::new();
    let before = observer.observe(schedule_digest(&stored));
    let document = body(
        true,
        &format!(r#"{NIGHT},{{"days":96,"start_minute":0,"end_minute":0}}"#),
        "15000",
        PARIS,
    );
    let ex = put(&mut stored, Mode::Normal, &document, "two_slots");
    assert_eq!((ex.status, ex.body.as_str()), (200, document.as_str()));
    assert_eq!(get(&stored, "two_slots_read").body, document);
    assert!(observer.observe(schedule_digest(&stored)) > before);
}

#[test]
fn a_schedule_never_set_is_off_and_empty() {
    assert_eq!(
        get(&Schedule::default(), "never_set").body,
        body(false, "", "null", "null")
    );
}

#[test]
fn scenario_seventh_slot() {
    let mut stored = night();
    let seven = [NIGHT; 7].join(",");
    let ex = put(
        &mut stored,
        Mode::Normal,
        &body(false, &seven, "null", "null"),
        "seventh_slot",
    );
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            422,
            r#"{"error":{"code":"invalid_field","field":"slots","min":0,"max":6}}"#
        )
    );
    assert_eq!(stored, night());
}

#[test]
fn scenario_on_without_a_time_zone() {
    let mut stored = Schedule::default();
    let ex = put(
        &mut stored,
        Mode::Normal,
        &body(true, NIGHT, "null", "null"),
        "on_without_zone",
    );
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            422,
            r#"{"error":{"code":"invalid_field","field":"time_zone"}}"#
        )
    );
    assert_eq!(stored, Schedule::default());
}

#[test]
fn every_rule_names_its_field_and_changes_nothing() {
    let month_13 = PARIS.replace(r#""month":3"#, r#""month":13"#);
    let same_month = PARIS.replace(r#""month":3"#, r#""month":10"#);
    let same_offset = PARIS.replace(r#""offset_min":120"#, r#""offset_min":60"#);
    let wide_offset = PARIS.replace(r#""offset_min":60"#, r#""offset_min":65596"#);
    let wide_minute = PARIS.replace(r#""minute":120"#, r#""minute":65656"#);
    let empty_name = PARIS.replace("Europe/Paris", "");
    let long_name = PARIS.replace("Europe/Paris", &"a".repeat(41));
    let cases = [
        ("slots", body(true, "", "null", PARIS)),
        (
            "slots",
            body(
                false,
                r#"{"days":0,"start_minute":0,"end_minute":60}"#,
                "null",
                "null",
            ),
        ),
        (
            "slots",
            body(
                false,
                r#"{"days":128,"start_minute":0,"end_minute":60}"#,
                "null",
                "null",
            ),
        ),
        // 257 would be Monday if it were truncated to a byte.
        (
            "slots",
            body(
                false,
                r#"{"days":257,"start_minute":0,"end_minute":60}"#,
                "null",
                "null",
            ),
        ),
        (
            "slots",
            body(
                false,
                r#"{"days":1,"start_minute":1440,"end_minute":60}"#,
                "null",
                "null",
            ),
        ),
        (
            "slots",
            body(
                false,
                r#"{"days":1,"start_minute":0,"end_minute":65596}"#,
                "null",
                "null",
            ),
        ),
        ("goal_wh", body(false, "", "999", "null")),
        ("goal_wh", body(false, "", "200001", "null")),
        ("time_zone", body(false, "", "null", &month_13)),
        ("time_zone", body(false, "", "null", &same_month)),
        ("time_zone", body(false, "", "null", &same_offset)),
        ("time_zone", body(false, "", "null", &wide_offset)),
        ("time_zone", body(false, "", "null", &wide_minute)),
        ("time_zone", body(false, "", "null", &empty_name)),
        ("time_zone", body(false, "", "null", &long_name)),
    ];
    for (i, (field, document)) in cases.iter().enumerate() {
        let mut stored = night();
        let ex = put(&mut stored, Mode::Normal, document, &format!("rule_{i}"));
        assert_eq!(ex.status, 422, "{document}");
        assert!(
            ex.body.contains(&format!(r#""field":"{field}""#)),
            "{document}: {}",
            ex.body
        );
        assert_eq!(stored, night());
    }
}

#[test]
fn a_document_of_the_wrong_shape_is_400() {
    let full = body(false, "", "null", "null");
    let unknown_in_zone = PARIS.replace(r#""name""#, r#""posix":1,"name""#);
    for (i, document) in [
        full.replace(r#""goal_wh":null,"#, ""),
        full.replace(r#","time_zone":null"#, ""),
        full.replace(r#""enabled":false"#, r#""enabled":false,"rev":1"#),
        body(
            false,
            r#"{"days":-1,"start_minute":0,"end_minute":0}"#,
            "null",
            "null",
        ),
        body(false, "", "null", &unknown_in_zone),
        body(
            false,
            "",
            "null",
            &PARIS.replace(r#","summer":{"#, r#","sommer":{"#),
        ),
    ]
    .iter()
    .enumerate()
    {
        let mut stored = night();
        let ex = put(&mut stored, Mode::Normal, document, &format!("shape_{i}"));
        assert_eq!(ex.status, 400, "{document}: {}", ex.body);
        assert_eq!(stored, night());
    }
}

#[test]
fn scenario_turned_off_in_mode_scheduled() {
    let mut stored = night();
    let ex = put(
        &mut stored,
        Mode::Scheduled,
        &body(false, NIGHT, "null", PARIS),
        "off_in_mode_scheduled",
    );
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (409, r#"{"error":{"code":"schedule_mode_active"}}"#)
    );
    assert_eq!(stored, night());
    // Still on, it may change in mode Scheduled; off, in the other modes.
    let changed = body(true, NIGHT, "15000", PARIS);
    assert_eq!(
        put(&mut stored, Mode::Scheduled, &changed, "changed_in_mode").status,
        200
    );
    for mode in [Mode::Normal, Mode::Solar, Mode::Off] {
        let off = body(false, NIGHT, "null", PARIS);
        assert_eq!(put(&mut stored, mode, &off, "turned_off").status, 200);
    }
}

#[test]
fn scenario_random_start_stored() {
    let mut stored = night();
    let mut observer = RevisionObserver::new();
    let before = observer.observe(schedule_digest(&stored));
    let document = with_window(&body(true, NIGHT, "null", PARIS), "30");
    let ex = put(&mut stored, Mode::Normal, &document, "random_start");
    assert_eq!((ex.status, ex.body.as_str()), (200, document.as_str()));
    assert_eq!(get(&stored, "random_start_read").body, document);
    assert!(observer.observe(schedule_digest(&stored)) > before);
}

#[test]
fn scenario_random_start_too_long() {
    // 256 would be off if it were truncated to a byte.
    for window in ["61", "256", "4294967295"] {
        let mut stored = night();
        let document = with_window(&body(true, NIGHT, "null", PARIS), window);
        let ex = put(
            &mut stored,
            Mode::Normal,
            &document,
            "random_start_too_long",
        );
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (
                422,
                r#"{"error":{"code":"invalid_field","field":"random_start_min","min":0,"max":60}}"#
            ),
            "{window}"
        );
        assert_eq!(stored, night());
    }
}

#[test]
fn scenario_random_start_left_out() {
    let mut stored = Schedule {
        random_start_min: 30,
        ..night()
    };
    let document = body(true, NIGHT, "null", PARIS).replace(r#""random_start_min":0,"#, "");
    let ex = put(
        &mut stored,
        Mode::Normal,
        &document,
        "random_start_left_out",
    );
    assert_eq!(ex.status, 400, "{}", ex.body);
    assert_eq!(stored.random_start_min, 30);
}

#[test]
fn scenario_cleared() {
    let mut stored = night();
    let cleared = body(false, "", "null", "null");
    let ex = put(&mut stored, Mode::Off, &cleared, "cleared");
    assert_eq!((ex.status, ex.body.as_str()), (200, cleared.as_str()));
    assert_eq!(get(&stored, "cleared_read").body, cleared);
    assert_eq!(stored, Schedule::default());
}

#[test]
fn scenario_largest_body() {
    let widest = r#"{"days":127,"start_minute":1439,"end_minute":1439}"#;
    // 40 characters, each of them two bytes on the wire.
    let zone = PARIS.replace("Europe/Paris", &r#"\""#.repeat(40));
    let document = with_window(&body(true, &[widest; 6].join(","), "200000", &zone), "60");
    assert!(document.len() <= 1024, "{} B", document.len());
    let mut stored = Schedule::default();
    let ex = put(&mut stored, Mode::Normal, &document, "largest");
    assert_eq!((ex.status, ex.body), (200, document));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    /// What is admitted is a valid schedule, and it is off only outside mode Scheduled.
    #[test]
    fn an_admitted_schedule_is_valid(
        enabled: bool,
        slots in proptest::collection::vec((0u32..300, 0u32..1500, 0u32..1500), 0..8),
        goal in proptest::option::of(0u32..300_000),
        zoned: bool,
        mode in prop_oneof![Just(Mode::Normal), Just(Mode::Off), Just(Mode::Solar), Just(Mode::Scheduled)],
    ) {
        let slots: Vec<String> = slots
            .iter()
            .map(|(d, s, e)| format!(r#"{{"days":{d},"start_minute":{s},"end_minute":{e}}}"#))
            .collect();
        let goal = goal.map_or("null".to_owned(), |g| g.to_string());
        let document = body(enabled, &slots.join(","), &goal, if zoned { PARIS } else { "null" });
        if let Ok(new) = put_schedule(document.as_bytes(), mode) {
            prop_assert!(new.is_valid());
            prop_assert!(mode != Mode::Scheduled || new.enabled);
        }
    }
}

#[test]
fn every_member_of_the_document_moves_the_revision() {
    let base = night();
    let mut others = vec![
        Schedule {
            random_start_min: 1,
            ..base
        },
        Schedule {
            enabled: false,
            ..base
        },
        Schedule {
            sun_outside: true,
            ..base
        },
        Schedule {
            goal_wh: Some(1_000),
            ..base
        },
        Schedule { zone: None, ..base },
        Schedule {
            slots: Slots::default(),
            ..base
        },
        on(slot(126, 1320, 360)),
        on(slot(127, 1321, 360)),
        on(slot(127, 1320, 361)),
    ];
    let zone = paris();
    let summer = zone.summer.unwrap();
    for zone in [
        Zone {
            name: ZoneName::new("Europe/Berlin").unwrap(),
            ..zone
        },
        Zone {
            offset_min: 0,
            ..zone
        },
        Zone {
            summer: None,
            ..zone
        },
        Zone {
            summer: Some(Summer {
                offset_min: 90,
                ..summer
            }),
            ..zone
        },
        Zone {
            summer: Some(Summer {
                start: Change {
                    week: 2,
                    ..summer.start
                },
                ..summer
            }),
            ..zone
        },
        Zone {
            summer: Some(Summer {
                end: Change {
                    minute: 181,
                    ..summer.end
                },
                ..summer
            }),
            ..zone
        },
    ] {
        others.push(Schedule {
            zone: Some(zone),
            ..base
        });
    }
    for other in others {
        assert_ne!(schedule_digest(&base), schedule_digest(&other), "{other:?}");
    }
}

// ---- mode Scheduled and the Boost commands ----

/// [`charging`], with the schedule in force and, when given, the clock.
fn scheduled(schedule: Schedule, unix_s: Option<u64>) -> ChargerHarness {
    let mut h = charging(16_000);
    h.set_schedule(schedule);
    if let Some(unix_s) = unix_s {
        h.set_wall_clock(unix_s);
    }
    h.advance(1_000);
    h
}

/// The state as the glue serves it, with the schedule view of the same publish.
fn state_of(h: &ChargerHarness, enabled: bool, case: &str) -> String {
    let ctx = StateContext {
        schedule_enabled: enabled,
        schedule: ScheduleView::read(&h.ch),
        solar: SolarView::read(&h.ch),
        ..context()
    };
    get_state(h, h.now, &ctx, case).body
}

fn assert_contains(body: &str, parts: &[&str]) {
    for part in parts {
        assert!(body.contains(part), "{part}: {body}");
    }
}

#[test]
fn scenario_schedule_off() {
    let mut h = charging(16_000);
    let before = h.ch.state(h.now).settings;
    let ex = post(&mut h, MODE, r#"{"mode":"scheduled"}"#, "schedule_off");
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (409, r#"{"error":{"code":"schedule_off"}}"#)
    );
    assert_eq!(h.ch.state(h.now).settings, before);
}

#[test]
fn the_new_routes_map_one_to_one() {
    let cases = [
        (
            MODE,
            r#"{"mode":"scheduled"}"#,
            Command::SetMode(Mode::Scheduled),
        ),
        (
            BOOST,
            r#"{"duration_s":7200}"#,
            Command::Boost {
                duration_s: Some(7_200),
            },
        ),
        (
            BOOST,
            r#"{"duration_s":null}"#,
            Command::Boost { duration_s: None },
        ),
        (STOP_BOOST, "{}", Command::StopBoost),
    ];
    for (path, body, want) in cases {
        let call = route(&request("POST", path, body)).expect("routed");
        assert!(
            matches!(call, Call::Command(c) if c == want),
            "{path} {body}"
        );
    }
    for body in ["{}", r#"{"duration_s":"2h"}"#, r#"{"duration_s":-1}"#] {
        let refused = route(&request("POST", BOOST, body)).expect_err("refused");
        assert_eq!(refused.status, 400, "{body}");
    }
}

#[test]
fn scenario_two_hours() {
    let mut h = scheduled(night(), Some(TUESDAY_19H));
    post(&mut h, MODE, r#"{"mode":"scheduled"}"#, "mode_scheduled");
    let ex = post(&mut h, BOOST, r#"{"duration_s":7200}"#, "boost_two_hours");
    assert_eq!(ex.status, 200);
    assert_contains(
        &state_of(&h, true, "boost_two_hours"),
        &[r#""boost":{"left_s":7200},"#, r#""mode":"scheduled""#],
    );
    let ex = post(&mut h, STOP_BOOST, "{}", "stop_boost");
    assert_eq!(ex.status, 200);
    assert_contains(&state_of(&h, true, "boost_stopped"), &[r#""boost":null,"#]);
    // Stopping when none runs succeeds too.
    assert_eq!(post(&mut h, STOP_BOOST, "{}", "stop_no_boost").status, 200);
}

#[test]
fn scenario_until_unplug() {
    let mut h = scheduled(night(), Some(TUESDAY_19H));
    post(&mut h, MODE, r#"{"mode":"scheduled"}"#, "mode_scheduled");
    let ex = post(
        &mut h,
        BOOST,
        r#"{"duration_s":null}"#,
        "boost_until_unplug",
    );
    assert_eq!(ex.status, 200);
    assert_contains(
        &state_of(&h, true, "boost_until_unplug"),
        &[r#""boost":{"left_s":null},"#],
    );
}

#[test]
fn scenario_mode_normal() {
    let mut h = charging(16_000);
    let ex = post(&mut h, BOOST, r#"{"duration_s":7200}"#, "boost_mode_normal");
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (409, r#"{"error":{"code":"boost_not_needed"}}"#)
    );
    assert_eq!(h.ch.boost(), None);
}

#[test]
fn a_boost_is_refused_as_a_resume_would_be() {
    let refused = |h: &mut ChargerHarness, body: &str, case: &str| {
        let ex = post(h, BOOST, r#"{"duration_s":7200}"#, case);
        assert_eq!((ex.status, ex.body.as_str()), (409, body));
        assert_eq!(h.ch.boost(), None);
    };

    let mut h = scheduled(night(), Some(TUESDAY_19H));
    post(&mut h, MODE, r#"{"mode":"off"}"#, "mode_off");
    refused(&mut h, r#"{"error":{"code":"mode_off"}}"#, "boost_mode_off");

    let mut h = scheduled(night(), Some(TUESDAY_19H));
    post(&mut h, MODE, r#"{"mode":"scheduled"}"#, "mode_scheduled");
    h.ctl.state = 0xFF;
    let at = h.ctl.at_line();
    h.inject(&at);
    refused(
        &mut h,
        r#"{"error":{"code":"controller_disabled"}}"#,
        "boost_disabled",
    );

    let mut ctl = FakeController::charging_v9();
    ctl.heartbeat_supported = false;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    h.set_schedule(night());
    post(&mut h, MODE, r#"{"mode":"scheduled"}"#, "mode_scheduled");
    refused(
        &mut h,
        r#"{"error":{"code":"gate_closed","gates":["heartbeat_unavailable"]}}"#,
        "boost_gate_closed",
    );
}

#[test]
fn a_boost_out_of_range_names_its_bounds() {
    let mut h = scheduled(night(), Some(TUESDAY_19H));
    post(&mut h, MODE, r#"{"mode":"scheduled"}"#, "mode_scheduled");
    for duration_s in [300, 100_000] {
        let ex = post(
            &mut h,
            BOOST,
            &format!(r#"{{"duration_s":{duration_s}}}"#),
            "boost_out_of_range",
        );
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (
                422,
                r#"{"error":{"code":"duration_out_of_range","min_s":900,"max_s":86400}}"#
            )
        );
    }
    assert_eq!(h.ch.boost(), None);
}

#[test]
fn the_time_left_counts_down_from_the_time_it_is_served() {
    let h = charging(16_000);
    let snapshot = Snapshot::read(&h.ch, h.now);
    let left = |until_ms, after_ms| {
        let ctx = StateContext {
            schedule: ScheduleView {
                boost: Some(BoostView { until_ms }),
                ..ScheduleView::EMPTY
            },
            ..context()
        };
        let now_ms = h.now + after_ms;
        exchange(|b| render::json(200, &state_doc(&snapshot, now_ms, &ctx), b)).body
    };
    let until = Some(h.now + 7_200_000);
    assert_contains(&left(until, 0), &[r#""left_s":7200}"#]);
    assert_contains(&left(until, 1), &[r#""left_s":7200}"#]);
    assert_contains(&left(until, 1_000), &[r#""left_s":7199}"#]);
    assert_contains(&left(until, 7_300_000), &[r#""left_s":0}"#]);
}

// ---- the state ----

/// Mode Scheduled with `schedule`, at `unix_s`.
fn waiting(schedule: Schedule, unix_s: u64) -> ChargerHarness {
    let mut h = scheduled(schedule, Some(unix_s - 1));
    h.command(Command::SetMode(Mode::Scheduled)).unwrap();
    h
}

#[test]
fn scenario_waiting_for_the_night() {
    let h = waiting(night(), TUESDAY_19H);
    assert_contains(
        &state_of(&h, true, "waiting_for_the_night"),
        &[r#""in_slot":false,"goal_reached":false,"now_minute":2580,"next_minute":2760}"#],
    );
}

#[test]
fn scenario_next_change_in_the_missing_hour() {
    // Sunday 28 March 2027, 01:59 in Paris.
    let h = waiting(on(slot(127, 130, 170)), 1_806_195_540);
    assert_contains(
        &state_of(&h, true, "missing_hour"),
        &[r#""now_minute":8759,"next_minute":10210}"#],
    );
}

#[test]
fn scenario_next_change_in_the_repeated_hour() {
    // Sunday 31 October 2027, the first 02:55 in Paris, then the second.
    let sunday = on(slot(64, 130, 170));
    let h = waiting(sunday, 1_824_944_100);
    assert_contains(
        &state_of(&h, true, "repeated_hour_first"),
        &[r#""now_minute":8815,"next_minute":8770}"#],
    );
    let h = waiting(sunday, 1_824_947_700);
    assert_contains(
        &state_of(&h, true, "repeated_hour_second"),
        &[r#""now_minute":8815,"next_minute":18850}"#],
    );
}

#[test]
fn scenario_slot_that_loses_a_week() {
    // Sunday 21 March 2027, 02:55 in Paris.
    let h = waiting(on(slot(64, 130, 170)), 1_805_594_100);
    assert_contains(
        &state_of(&h, true, "loses_a_week"),
        &[r#""next_minute":28930}"#],
    );
}

#[test]
fn scenario_time_unknown() {
    let mut h = scheduled(night(), None);
    h.command(Command::SetMode(Mode::Scheduled)).unwrap();
    h.advance(5_000);
    let ctx = StateContext {
        clock: config::clock::ClockStatus::Unset,
        schedule_enabled: true,
        schedule: ScheduleView::read(&h.ch),
        ..context()
    };
    assert_contains(
        &get_state(&h, h.now, &ctx, "time_unknown").body,
        &[
            r#""in_slot":null,"goal_reached":false,"now_minute":null,"next_minute":null}"#,
            r#""clock":{"state":"unset""#,
            r#""closed_gates":["schedule"]"#,
        ],
    );
}

#[test]
fn scenario_client_that_does_not_know_them() {
    let h = waiting(night(), TUESDAY_19H);
    let snapshot = Snapshot::read(&h.ch, h.now);
    let render_with = |enabled, view| {
        let ctx = StateContext {
            schedule_enabled: enabled,
            schedule: view,
            ..context()
        };
        exchange(|b| render::json(200, &state_doc(&snapshot, h.now, &ctx), b)).body
    };
    let without = render_with(false, ScheduleView::EMPTY);
    let with = render_with(
        true,
        ScheduleView {
            status: ScheduleStatus {
                in_slot: Some(false),
                goal_reached: false,
                now_minute: Some(2580),
                next_minute: Some(2760),
            },
            boost: Some(BoostView { until_ms: None }),
        },
    );
    // The two new members are the only difference.
    let strip = |body: &str| {
        let from = body.find(r#""boost":"#).expect("boost");
        let to = body.find(r#""closed_gates""#).expect("closed_gates");
        format!("{}{}", &body[..from], &body[to..])
    };
    assert_eq!(strip(&with), strip(&without));
    assert!(without.len() <= STATE_BUF);
}

/// Mode Scheduled in Paris, Tuesday 19:00, the sun option on, with a meter.
fn sunny(schedule: Schedule, unix_s: u64, sun: Sun) -> House {
    let mut house = House::new(option_on(), Mode::Solar, sun);
    house.h.set_schedule(Schedule {
        sun_outside: true,
        ..schedule
    });
    house.h.set_wall_clock(unix_s);
    house.start();
    house.run(60_000);
    house.h.command(Command::SetMode(Mode::Scheduled)).unwrap();
    house
}

#[test]
fn scenario_sun_outside_the_slots() {
    let mut house = sunny(night(), TUESDAY_19H, Sun::Spare(-300));
    house.run(120_000);
    assert_contains(
        &state_of(&house.h, true, "sun_outside_waiting"),
        &[r#""in_slot":false"#, r#""state":"waiting""#],
    );
    house
        .h
        .command(Command::Boost { duration_s: None })
        .unwrap();
    house.run(1_000);
    assert_contains(
        &state_of(&house.h, true, "sun_outside_boosted"),
        &[r#""solar":{"enabled":true,"state":"off""#],
    );
    // And in a slot: one from 19:00, the goal not reached.
    house.h.command(Command::StopBoost).unwrap();
    house.h.set_schedule(Schedule {
        sun_outside: true,
        ..on(slot(127, 1140, 1300))
    });
    house.run(60_000);
    assert_contains(
        &state_of(&house.h, true, "sun_in_a_slot"),
        &[
            r#""in_slot":true,"goal_reached":false"#,
            r#""solar":{"enabled":true,"state":"off""#,
        ],
    );
}

#[test]
fn scenario_sun_in_a_slot_with_the_goal_reached() {
    // Wednesday 2027-01-13, 12:00 in Paris; a slot of 12:00 to 16:00; 8 A of surplus.
    let schedule = Schedule {
        goal_wh: Some(1_000),
        ..on(slot(127, 720, 960))
    };
    let mut house = sunny(schedule, 1_799_838_000, Sun::Spare(1_900));
    house.run(1_800_000);
    assert_contains(
        &state_of(&house.h, true, "goal_reached_sun"),
        &[
            r#""in_slot":true,"goal_reached":true"#,
            r#""state":"following""#,
        ],
    );
}
