//! Scenarios of the change `m3-controller-health`, task 1.1: the `$GF` poll (delta `rapi-link`,
//! design D5), the state of each safety check and the fault counts (delta `controller-health`,
//! design D6).
mod link_support;

use link_support::{line, FakeController, Harness, Override};
use proptest::prelude::*;
use rapi::link::{
    CheckState, FeatureOutcome, Health, Link, LinkConfig, LinkEvent, SafetyCheck, Start, TargetKind,
};
use rapi::typed::FaultCounters;
use rapi::Feature;

const RUN_16: TargetKind = TargetKind::Run {
    current_a: 16,
    start: Start::Unlock,
};
const GF_PERIOD_MS: u64 = 300_000;
const FAULT_READ_MS: u64 = 5000;
const REPLY_TIMEOUT_MS: u64 = 2000;

fn times(h: &Harness, body: &str) -> Vec<u64> {
    h.sent
        .iter()
        .filter(|s| s.body == body)
        .map(|s| s.at_ms)
        .collect()
}

/// The controller goes to `state` and says so.
fn enter(h: &mut Harness, state: u8) {
    h.ctl.state = state;
    h.inject(&line(&format!("AT {state:02x} 01 16 0000")));
}

fn silent_to_gf(ctl: &mut FakeController) {
    for _ in 0..20 {
        ctl.override_next("GF", Override::Mute);
    }
}

/// Never down nor synced again since the first sync, and no gap in the pulses or the polls longer
/// than their period and one reply timeout.
fn assert_undisturbed(h: &Harness) {
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.link.snapshot().sync_generation, 1);
    assert!(!h.has_event(LinkEvent::Down));
    for (body, period_ms) in [("SY", 10_000), ("GG", 1000), ("GS", 5000), ("GC", 5000)] {
        let sent = times(h, body);
        assert!(sent.len() > 10, "{body} sent {} times", sent.len());
        for w in sent.windows(2) {
            let gap_ms = w[1] - w[0];
            assert!(
                gap_ms <= period_ms + REPLY_TIMEOUT_MS,
                "{body}: {gap_ms} ms before {}",
                w[1]
            );
        }
    }
}

// ---------------------------------------------------------------- the `$GF` poll

#[test]
fn fault_counters_are_read_after_the_resync_then_every_period() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(2 * GF_PERIOD_MS + 1000);
    assert_eq!(times(&h, "GF"), [0, GF_PERIOD_MS, 2 * GF_PERIOD_MS]);
}

#[test]
fn scenario_fault_counted() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(20_000);
    enter(&mut h, 0x07);
    h.ctl.fault_counts = [0, 1, 0];
    h.advance(20_000);
    assert_eq!(times(&h, "GF"), [0, 20_000 + FAULT_READ_MS]);
    let counts = h.link.snapshot().fault_counters.expect("read");
    assert_eq!(counts.value.no_ground_trips, 1);
}

#[test]
fn scenario_fault_counters_refused() {
    let mut ctl = FakeController::charging_v9();
    ctl.absent.push("GF");
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(GF_PERIOD_MS + 1000);
    assert_eq!(times(&h, "GF"), [0, GF_PERIOD_MS]);
    assert_undisturbed(&h);
}

#[test]
fn scenario_fault_counters_never_answered() {
    let mut ctl = FakeController::charging_v9();
    silent_to_gf(&mut ctl);
    let mut h = Harness::started(ctl, Some(RUN_16));
    let second = REPLY_TIMEOUT_MS + GF_PERIOD_MS;
    // The reading after a fault comes due while the poll waits for its answer: two in a row.
    h.advance(second - 4000 - h.now);
    enter(&mut h, 0x07);
    h.advance(1000);
    enter(&mut h, 0x03);
    h.advance(4 * GF_PERIOD_MS);
    let sent = times(&h, "GF");
    let after_fault = second + REPLY_TIMEOUT_MS;
    assert_eq!(sent[..3], [0, second, after_fault]);
    let third = after_fault + REPLY_TIMEOUT_MS + GF_PERIOD_MS;
    assert_eq!(sent[3], third, "back to the period");
    assert_undisturbed(&h);
}

#[test]
fn scenario_fault_already_there_at_the_resync() {
    let mut ctl = FakeController::charging_v9();
    ctl.state = 0x07;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(60_000);
    assert_eq!(times(&h, "GF"), [0, FAULT_READ_MS]);
}

#[test]
fn scenario_fault_that_comes_and_goes() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(20_000);
    for _ in 0..6 {
        enter(&mut h, 0x07);
        h.advance(1500);
        enter(&mut h, 0x03);
        h.advance(1500);
    }
    h.advance(20_000);
    // Entries at 20, 23, 26, 29, 32 and 35 s: read for the first, then the first one after it.
    assert_eq!(times(&h, "GF"), [0, 25_000, 31_000, 37_000]);
}

/// Neither the resync nor the answer to its `$GF` moves the reading that a fault asked for.
#[test]
fn resync_does_not_move_the_reading_after_a_fault() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(20_000);
    enter(&mut h, 0x07);
    h.advance(2000);
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    h.advance(20_000);
    assert_eq!(h.link.snapshot().sync_generation, 2);
    assert_eq!(times(&h, "GF"), [0, 22_000, 20_000 + FAULT_READ_MS]);
}

proptest! {
    /// Design D5: a controller that answers everything but `$GF` keeps its link, whatever the faults
    /// and their times.
    #[test]
    fn unanswered_fault_counters_never_take_the_link_down(
        steps in prop::collection::vec((0u64..60_000, 0x02u8..=0x08), 1..30),
    ) {
        let mut ctl = FakeController::charging_v9();
        for _ in 0..100 {
            ctl.override_next("GF", Override::Mute);
        }
        let mut h = Harness::started(ctl, Some(RUN_16));
        for (wait_ms, state) in steps {
            h.advance(wait_ms);
            enter(&mut h, state);
        }
        h.advance(20_000);
        prop_assert_eq!(h.link.health(), Health::Up);
        prop_assert!(!h.has_event(LinkEvent::Down));
    }
}

// ---------------------------------------------------------------- counts

#[test]
fn scenario_counts_read() {
    let mut ctl = FakeController::charging_v9();
    ctl.fault_counts = [0, 0xe, 0];
    let h = Harness::started(ctl, Some(RUN_16));
    let counts = h.link.snapshot().fault_counters.expect("read");
    assert_eq!(
        counts.value,
        FaultCounters {
            gfi_trips: 0,
            no_ground_trips: 14,
            stuck_relay_trips: 0,
        }
    );
}

#[test]
fn scenario_controller_refuses_the_command() {
    let mut ctl = FakeController::charging_v9();
    ctl.absent.push("GF");
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(20_000);
    assert_eq!(h.link.snapshot().fault_counters, None);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0x03, 16));
}

#[test]
fn failed_reading_keeps_the_last_counts() {
    let mut ctl = FakeController::charging_v9();
    ctl.fault_counts = [1, 2, 3];
    let mut h = Harness::started(ctl, Some(RUN_16));
    let read = h.link.snapshot().fault_counters;
    assert!(read.is_some());
    h.ctl.fault_counts = [9, 9, 9];
    for reply in [Override::Nk(""), Override::Mute, Override::Ok("1 x")] {
        h.ctl.override_next("GF", reply);
        h.advance(GF_PERIOD_MS + REPLY_TIMEOUT_MS);
        assert_eq!(h.link.snapshot().fault_counters, read);
    }
    assert_eq!(h.ctl.pending_overrides(), 0);
    h.advance(GF_PERIOD_MS + REPLY_TIMEOUT_MS);
    assert_ne!(h.link.snapshot().fault_counters, read);
}

// ---------------------------------------------------------------- safety checks

/// The checks as read from a controller of this version with these `$GE` flags.
fn checks(version: &'static str, ge_flags: u16) -> [CheckState; 8] {
    let mut ctl = FakeController::charging_v9();
    ctl.version = version;
    ctl.ge_flags = ge_flags;
    let h = Harness::started(ctl, Some(RUN_16));
    SafetyCheck::ALL.map(|c| h.link.snapshot().check_state(c))
}

/// `state` for every check, except those listed.
fn all_but(state: CheckState, except: &[(SafetyCheck, CheckState)]) -> [CheckState; 8] {
    SafetyCheck::ALL.map(|c| {
        let other = except.iter().find(|(check, _)| *check == c);
        other.map_or(state, |(_, state)| *state)
    })
}

#[test]
fn scenario_all_checks_on() {
    for version in ["9.0.0.core", "D9.0.0.legacy", "9.0.0.SAMD"] {
        assert_eq!(checks(version, 0), [CheckState::On; 8], "{version}");
    }
}

#[test]
fn each_check_is_read_from_its_own_flag() {
    for (check, flag) in [
        (SafetyCheck::Diode, 0x0002),
        (SafetyCheck::Vent, 0x0004),
        (SafetyCheck::Ground, 0x0008),
        (SafetyCheck::StuckRelay, 0x0010),
        (SafetyCheck::GfiSelfTest, 0x0200),
        (SafetyCheck::Temperature, 0x0400),
        (SafetyCheck::BootLock, 0x2000),
        (SafetyCheck::OverCurrent, 0x4000),
    ] {
        let expected = all_but(CheckState::On, &[(check, CheckState::Off)]);
        assert_eq!(checks("9.0.0.core", flag), expected, "{check:?}");
    }
}

#[test]
fn scenario_older_controller() {
    let absent = [
        (SafetyCheck::OverCurrent, CheckState::NotReported),
        (SafetyCheck::BootLock, CheckState::NotReported),
    ];
    // Their v9 bits mean nothing there.
    for flags in [0, 0x6000] {
        assert_eq!(checks("8.2.3.T2", flags), all_but(CheckState::On, &absent));
    }
}

#[test]
fn scenario_build_without_a_boot_lock() {
    let boot_lock = |state| all_but(CheckState::On, &[(SafetyCheck::BootLock, state)]);
    assert_eq!(
        checks("9.0.0.noWIFI", 0),
        boot_lock(CheckState::NotReported)
    );
    // A flag that says disabled is certain on any build.
    assert_eq!(checks("9.0.0.noWIFI", 0x2000), boot_lock(CheckState::Off));
}

#[test]
fn scenario_untested_version() {
    let ground = [(SafetyCheck::Ground, CheckState::Off)];
    // Unreadable, untested generation, and a build that Nova does not know.
    for version in ["banana", "10.0.0", "7.1.3", "9.0.0.weird"] {
        assert_eq!(
            checks(version, 0x0008),
            all_but(CheckState::NotReported, &ground),
            "{version}"
        );
    }
}

#[test]
fn scenario_before_the_first_sync() {
    let link = Link::new(LinkConfig::default());
    for check in SafetyCheck::ALL {
        assert_eq!(link.snapshot().check_state(check), CheckState::NotReported);
    }
}

#[test]
fn check_state_follows_a_feature_change() {
    let mut ctl = FakeController::charging_v9();
    ctl.ge_flags = 0x0008;
    let mut h = Harness::started(ctl, Some(RUN_16));
    let ground = |h: &Harness| h.link.snapshot().check_state(SafetyCheck::Ground);
    assert_eq!(ground(&h), CheckState::Off);
    let id = h.request_feature(Feature::GroundCheck, true).unwrap();
    h.advance(5000);
    assert!(h.has_event(LinkEvent::FeatureDone {
        id,
        outcome: FeatureOutcome::Applied,
    }));
    assert_eq!(ground(&h), CheckState::On);
}

#[test]
fn scenario_gfi_self_test_disabled_on_the_controller() {
    let mut ctl = FakeController::charging_v9();
    ctl.ge_flags = 0x0200;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(30_000);
    let warned = |e: &LinkEvent| matches!(e, LinkEvent::SafetyCheckDisabled(_));
    assert!(!h.events.iter().any(|e| warned(&e.event)));
    assert!(h.sent.iter().all(|s| !s.body.starts_with("FF")));
    assert_eq!(
        h.link.snapshot().check_state(SafetyCheck::GfiSelfTest),
        CheckState::Off
    );
}

// ---------------------------------------------------------------- current answered to

/// Design D2: set by `$OK` and by `$NK <amps>`, not by a `$SC` in flight; gone after a failure.
#[test]
fn current_applied_for_is_the_last_target_answered() {
    let run = |current_a| TargetKind::Run {
        current_a,
        start: Start::Unlock,
    };
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    assert_eq!(h.link.current_applied_for(), Some(16));
    h.ctl.override_next("SC", Override::Nk("10"));
    h.core = Some(run(20));
    h.set_target(run(20));
    assert_eq!(h.link.current_applied_for(), Some(20));
    assert_eq!(h.link.snapshot().capacity_a.unwrap().value, 10);
    h.ctl.override_next("SC", Override::Mute);
    h.core = Some(run(12));
    h.set_target(run(12));
    assert_eq!(h.link.current_applied_for(), Some(20), "12 A in flight");
    h.advance(REPLY_TIMEOUT_MS - 1);
    assert_eq!(h.link.current_applied_for(), Some(20));
    // No answer, then the one sent again.
    h.ctl.override_next("SC", Override::Mute);
    h.advance(1);
    assert_eq!(h.link.current_applied_for(), None);
    h.advance(REPLY_TIMEOUT_MS);
    assert_eq!(h.link.current_applied_for(), Some(12));
    let ab = h.ctl.reboot(h.now, 0x03);
    h.ctl.mute = true;
    h.inject(&ab);
    assert_eq!(h.link.current_applied_for(), None);
}
