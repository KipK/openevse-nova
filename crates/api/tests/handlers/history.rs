//! `m4-session-history` task 2.1 (spec `local-api`, "The session history is one read"), L1: the
//! real `config` manager, router and renderers.
use api::render::STATE_BUF;
use api::route::Call;
use api::state::{EnergyView, StateContext};
use config::{
    encode, ConfigManager, EnergyRecord, HistoryStorage, Record, RecordKey, HISTORY_ROWS,
};
use evse_core::charger::{ChargerConfig, EnergyCounters};
use evse_core::energy::ClosedSession;

use crate::charger_support::{normal, ChargerHarness};
use crate::contract::assert_declared;
use crate::link_support::FakeController;
use crate::samples::{exchange, request, route, sample, Exchange};
use crate::state::{context, get_state};

const HISTORY: &str = "/api/v1/history";

/// `GET /api/v1/history` as the firmware glue serves it: route, read the list, render.
fn get_history(config: &ConfigManager, case: &str) -> Exchange {
    let call = route(&request("GET", HISTORY, "")).expect("routed");
    assert!(matches!(call, Call::GetHistory));
    let ex = exchange(|buf| api::history::render(config.history(), buf));
    assert_declared("GET", HISTORY, &ex);
    sample("SessionHistory", case, &ex);
    ex
}

fn row(started_at_s: u32, charge_time_s: u32, energy_wh: u32) -> ClosedSession {
    ClosedSession {
        started_at_s,
        charge_time_s,
        energy_wh,
    }
}

/// A unit that read `rows`, oldest first, at boot.
fn unit(rows: impl IntoIterator<Item = ClosedSession>) -> ConfigManager {
    let mut config = ConfigManager::load(&[], [1, 2, 3]);
    config.restore_history(HistoryStorage::Usable, rows);
    config
}

#[test]
fn scenario_two_sessions() {
    let config = unit([row(1_798_459_608, 7_510, 12_400), row(0, 75, 120)]);
    let ex = get_history(&config, "two_sessions");
    assert_eq!(ex.status, 200);
    assert_eq!(
        ex.body,
        r#"{"started_at_s":[null,1798459608],"charge_time_s":[75,7510],"energy_wh":[120,12400]}"#
    );
}

#[test]
fn scenario_no_session() {
    let ex = get_history(&unit([]), "no_session");
    assert_eq!(ex.status, 200);
    assert_eq!(
        ex.body,
        r#"{"started_at_s":[],"charge_time_s":[],"energy_wh":[]}"#
    );
}

#[test]
fn scenario_largest_answer() {
    let widest = row(u32::MAX, u32::MAX, u32::MAX);
    let config = unit([widest; HISTORY_ROWS]);
    // `exchange` renders into `STATE_BUF` bytes and panics if the body does not fit.
    let ex = get_history(&config, "largest");
    assert_eq!(ex.body.len(), 1_700);
    assert!(ex.body.len() <= STATE_BUF);
}

#[test]
fn scenario_other_site_or_method() {
    let mut foreign = request("GET", HISTORY, "");
    foreign.origin = Some(b"http://evil.example");
    let refused = route(&foreign).expect_err("refused");
    assert_eq!(refused.status, 403);
    assert!(refused.body.contains("origin_rejected"), "{}", refused.body);
    assert_declared("GET", HISTORY, &refused);

    let delete = route(&request("DELETE", HISTORY, "")).expect_err("refused");
    assert_eq!(delete.status, 405);
}

#[test]
fn scenario_session_just_ended() {
    // A session of 5000 Wh, open, after an older one in the list.
    let record = encode(&Record::Energy(EnergyRecord {
        total_mwh: 9_000_000,
        session_mwh: 5_000_000,
        session_time_s: 3_600,
        session_open: true,
        importable: false,
        session_started_at_s: 1_798_459_608,
    }))
    .expect("encodes");
    let mut config = ConfigManager::load(&[(RecordKey::Energy, &record)], [1, 2, 3]);
    config.restore_history(HistoryStorage::Usable, [row(0, 75, 120)]);

    let h = ChargerHarness::new(
        ChargerConfig::new(0),
        normal(16_000),
        FakeController::idle_v9(),
    );
    let state = |config: &ConfigManager, case| {
        let ctx = StateContext {
            energy: EnergyView::of(config.energy_meter()),
            ..context()
        };
        get_state(&h, h.now, &ctx, case).body
    };
    let mut counters = EnergyCounters::default();
    let mut reading = |config: &mut ConfigManager, now_ms| {
        counters.presence = Some(false);
        counters.settled = true;
        counters.reading_at_ms = Some(now_ms);
        config.observe_energy(now_ms, now_ms, &counters, None)
    };

    assert!(state(&config, "history_before_end").contains(r#""session_open":true"#));
    assert!(!get_history(&config, "before_end").body.contains("5000"));

    let _ = reading(&mut config, 1_000);
    let _ = reading(&mut config, 2_000);
    assert!(state(&config, "history_after_end").contains(r#""session_open":false"#));
    assert_eq!(
        get_history(&config, "just_ended").body,
        r#"{"started_at_s":[1798459608,null],"charge_time_s":[3600,75],"energy_wh":[5000,120]}"#
    );
}
