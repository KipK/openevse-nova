//! L1: the Wi-Fi link policy (design D10, task 4.1, spec `network`), driven the way the firmware's
//! `wifi` task drives it.
use config::wifi::{
    Action, Radio, WifiPolicy, ACCESS_REQUEST_MAX_AGE_MS, AP_FALLBACK_MS, AP_WINDOW_MS,
    SETUP_RESTART_MS, STA_AP_CLIENT_RETRY_MS, STA_BACKOFF_MAX_MS,
};

/// Take the radio configuration the policy asks for first and report it applied.
fn apply_radio(p: &mut WifiPolicy, now: u64, expect: Radio) {
    assert_eq!(p.poll(now), Action::ApplyRadio(expect));
    p.radio_applied();
}

/// Run the owner's loop until `until`: every attempt takes `attempt_ms` and fails. Returns the
/// start time of each attempt; an `ApplyRadio` is applied and recorded in `radio_changes`.
fn run_failing(
    p: &mut WifiPolicy,
    mut now: u64,
    until: u64,
    attempt_ms: u64,
    radio_changes: &mut Vec<(u64, Radio)>,
) -> (Vec<u64>, u64) {
    let mut starts = Vec::new();
    while now < until {
        match p.poll(now) {
            Action::Connect => {
                starts.push(now);
                now += attempt_ms;
                p.station_failed(now);
            }
            Action::ApplyRadio(r) => {
                radio_changes.push((now, r));
                p.radio_applied();
            }
            Action::Wait => now = p.next_deadline_ms().expect("a deadline").max(now + 1),
        }
    }
    (starts, now)
}

#[test]
fn scenario_fresh_unit() {
    // Spec `network` "Fresh unit": the access point and an idle station from the start, and no
    // station attempt, ever (design D10 option A, F-I7).
    let mut p = WifiPolicy::new(0, false);
    assert!(!p.ap_up());
    apply_radio(&mut p, 0, Radio::ApAndStation);
    assert!(p.ap_up());
    for t in [0, 1_000, 61_000, 3_600_000, u64::MAX / 2] {
        assert_eq!(p.poll(t), Action::Wait, "no Connect at {t}");
    }
    assert_eq!(p.next_deadline_ms(), None);
    // The setup phone comes and goes: still no attempt, no mode change.
    p.ap_client_joined();
    assert_eq!(p.poll(120_000), Action::Wait);
    p.ap_client_left();
    assert_eq!(p.poll(240_000), Action::Wait);
    assert_eq!(p.radio(), Radio::ApAndStation);
}

#[test]
fn scenario_station_retries_back_off_to_ten_seconds() {
    let mut p = WifiPolicy::new(0, true);
    apply_radio(&mut p, 0, Radio::StationOnly);
    assert!(!p.ap_up());
    let mut starts = Vec::new();
    let mut now = 0;
    // Attempts of 500 ms each: gaps are the backoff after the end of the previous one.
    while now < 55_000 {
        match p.poll(now) {
            Action::Connect => {
                starts.push(now);
                now += 500;
                p.station_failed(now);
            }
            Action::Wait => {
                let due = p.next_deadline_ms().unwrap();
                assert!(due > now);
                assert_eq!(p.poll(due - 1), Action::Wait, "never before the deadline");
                now = due;
            }
            a => panic!("{a:?}"),
        }
    }
    let gaps: Vec<u64> = starts.windows(2).map(|w| w[1] - w[0] - 500).collect();
    assert_eq!(&gaps[..5], &[1_000, 2_000, 4_000, 8_000, 10_000]);
    assert!(gaps.iter().all(|g| *g <= STA_BACKOFF_MAX_MS), "{gaps:?}");
    assert!(
        gaps[4..].iter().all(|g| *g == STA_BACKOFF_MAX_MS),
        "{gaps:?}"
    );
}

#[test]
fn scenario_owners_network_gone_starts_the_access_point_after_sixty_seconds() {
    let mut p = WifiPolicy::new(0, true);
    apply_radio(&mut p, 0, Radio::StationOnly);
    let mut changes = Vec::new();
    let (_, now) = run_failing(&mut p, 0, 130_000, 1_500, &mut changes);
    assert_eq!(changes.len(), 1, "{changes:?}");
    let (at, radio) = changes[0];
    assert_eq!(radio, Radio::ApAndStation);
    assert!(
        (AP_FALLBACK_MS..AP_FALLBACK_MS + 2_000).contains(&at),
        "{at}"
    );
    assert!(p.ap_up());
    // Retries go on with the access point up, at the backoff.
    let (starts, _) = run_failing(&mut p, now, now + 120_000, 1_500, &mut changes);
    assert!(starts.len() >= 8, "{starts:?}");
}

#[test]
fn scenario_access_point_stops_when_the_station_connects() {
    let mut p = WifiPolicy::new(0, true);
    apply_radio(&mut p, 0, Radio::StationOnly);
    assert_eq!(p.poll(0), Action::Connect);
    p.station_failed(100);
    apply_radio(&mut p, 60_000, Radio::ApAndStation);
    p.ap_client_joined();
    // The next attempt is the slow one, and it succeeds.
    let due = p.next_deadline_ms().unwrap();
    assert_eq!(p.poll(due), Action::Connect);
    p.station_connected(due + 800);
    // The access point stops, its client count goes with it, and the restart is a new outage.
    assert_eq!(p.radio(), Radio::StationOnly);
    assert_eq!(p.ap_clients(), 0);
    apply_radio(&mut p, due + 900, Radio::StationOnly);
    assert!(!p.ap_up());
    assert_eq!(
        p.poll(due + 900),
        Action::Connect,
        "reconnect at once, the access point stays off"
    );
    p.station_connected(due + 1_700);
    assert!(p.station_up());
    assert_eq!(p.poll(due + 2_000), Action::Wait);
}

#[test]
fn scenario_setup_client_slows_the_station_to_one_attempt_a_minute() {
    let mut p = WifiPolicy::new(0, true);
    apply_radio(&mut p, 0, Radio::StationOnly);
    assert_eq!(p.poll(0), Action::Connect);
    p.station_failed(1_000);
    apply_radio(&mut p, 60_000, Radio::ApAndStation);
    p.ap_client_joined();
    let mut changes = Vec::new();
    let (starts, now) = run_failing(&mut p, 60_000, 400_000, 2_000, &mut changes);
    assert!(changes.is_empty());
    assert!(starts.len() >= 4, "{starts:?}");
    for w in starts.windows(2) {
        assert!(w[1] - w[0] >= STA_AP_CLIENT_RETRY_MS, "{starts:?}");
    }
    assert_eq!(p.ap_clients(), 1, "the client stays associated");
    // The client leaves: back to the backoff.
    p.ap_client_left();
    assert_eq!(p.ap_clients(), 0);
    assert!(p.next_deadline_ms().unwrap() <= now + STA_BACKOFF_MAX_MS);
}

#[test]
fn scenario_client_joining_a_backoff_in_progress_pushes_the_retry_out() {
    let mut p = WifiPolicy::new(0, true);
    apply_radio(&mut p, 0, Radio::StationOnly);
    assert_eq!(p.poll(0), Action::Connect);
    p.station_failed(1_000);
    assert_eq!(p.next_deadline_ms(), Some(2_000));
    p.ap_client_joined();
    // 60 s after the failed attempt; the access point (60 s after the outage began) is due first.
    assert_eq!(p.next_deadline_ms(), Some(AP_FALLBACK_MS));
    assert_eq!(p.poll(2_000), Action::Wait);
    apply_radio(&mut p, AP_FALLBACK_MS, Radio::ApAndStation);
    assert_eq!(p.next_deadline_ms(), Some(1_000 + STA_AP_CLIENT_RETRY_MS));
}

#[test]
fn scenario_access_point_reboots_while_connected() {
    let mut p = WifiPolicy::new(0, true);
    apply_radio(&mut p, 0, Radio::StationOnly);
    assert_eq!(p.poll(0), Action::Connect);
    p.station_connected(800);
    assert_eq!(p.poll(5_000), Action::Wait);
    assert_eq!(p.next_deadline_ms(), None);
    // The network drops at 100 s: a fresh outage, the first retry at once, the access point 60 s on.
    p.station_failed(100_000);
    assert_eq!(p.poll(100_000), Action::Connect);
    p.station_failed(101_500);
    assert_eq!(p.poll(101_500), Action::Wait);
    assert_eq!(p.poll(159_999), Action::Connect);
    p.station_failed(160_000);
    assert_eq!(p.poll(160_000), Action::ApplyRadio(Radio::ApAndStation));
    // It was back well before 60 s: no access point at all.
    let mut q = WifiPolicy::new(0, true);
    apply_radio(&mut q, 0, Radio::StationOnly);
    assert_eq!(q.poll(0), Action::Connect);
    q.station_connected(800);
    q.station_failed(100_000);
    assert_eq!(q.poll(100_000), Action::Connect);
    q.station_connected(130_000);
    assert_eq!(q.poll(200_000), Action::Wait);
    assert_eq!(q.radio(), Radio::StationOnly);
}

#[test]
fn scenario_radio_refusal_is_asked_again() {
    let mut p = WifiPolicy::new(0, false);
    assert_eq!(p.poll(0), Action::ApplyRadio(Radio::ApAndStation));
    // The owner could not apply it and does not call `radio_applied`.
    assert_eq!(p.poll(5_000), Action::ApplyRadio(Radio::ApAndStation));
    assert!(!p.ap_up());
    assert_eq!(p.next_deadline_ms(), Some(0));
}

#[test]
fn scenario_an_attempt_in_flight_is_never_doubled() {
    let mut p = WifiPolicy::new(0, true);
    apply_radio(&mut p, 0, Radio::StationOnly);
    assert_eq!(p.poll(0), Action::Connect);
    assert_eq!(p.poll(30_000), Action::Wait);
    assert_eq!(p.next_deadline_ms(), None);
    // The owner timed it out: the policy moves on, and the outage is already over a minute old.
    p.station_failed(70_000);
    assert_eq!(p.poll(70_000), Action::ApplyRadio(Radio::ApAndStation));
}

/// One step of the owner's loop, driven by arbitrary inputs.
#[derive(Clone, Copy, Debug)]
enum Step {
    Advance(u16),
    AttemptFails,
    AttemptSucceeds,
    ClientJoins,
    ClientLeaves,
    Loss,
    RadioRefused,
    /// A request from the board, made that long ago.
    BoardAsks(u16),
    Held(bool),
}

mod invariants {
    use super::*;
    use proptest::prelude::*;

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            (0u16..30_000).prop_map(Step::Advance),
            Just(Step::AttemptFails),
            Just(Step::AttemptSucceeds),
            Just(Step::ClientJoins),
            Just(Step::ClientLeaves),
            Just(Step::Loss),
            Just(Step::RadioRefused),
            (0u16..40_000).prop_map(Step::BoardAsks),
            any::<bool>().prop_map(Step::Held),
        ]
    }

    proptest! {
        /// F-I7 and spec `network` "Fresh unit": with the access point up the radio is
        /// AP+STA (`Radio` has no access-point-only value); with no stored SSID the policy
        /// never asks for a connection and never leaves AP+STA, whatever happens to it.
        #[test]
        fn the_radio_is_never_ap_only_and_an_idle_station_never_connects(
            has_ssid in any::<bool>(),
            steps in proptest::collection::vec(step(), 0..120),
        ) {
            let mut p = WifiPolicy::new(0, has_ssid);
            let mut now = 0u64;
            let mut connecting = false;
            let mut held = false;
            for s in steps {
                match s {
                    Step::Advance(ms) => now += u64::from(ms),
                    Step::AttemptFails if connecting => {
                        connecting = false;
                        p.station_failed(now);
                    }
                    Step::AttemptSucceeds if connecting => {
                        connecting = false;
                        p.station_connected(now);
                    }
                    Step::ClientJoins => p.ap_client_joined(),
                    Step::ClientLeaves => p.ap_client_left(),
                    Step::Loss => p.station_failed(now),
                    // As the task asks: between operations, and not while held.
                    Step::BoardAsks(age) if !connecting && !held => {
                        let age = u64::from(age);
                        let taken = p.open_ap_window(now.saturating_sub(age), now);
                        prop_assert_eq!(taken, now.min(age) <= ACCESS_REQUEST_MAX_AGE_MS);
                    }
                    Step::Held(h) => held = h,
                    _ => {}
                }
                p.set_held(held);
                let radio_refused = matches!(s, Step::RadioRefused);
                match p.poll(now) {
                    Action::Connect => {
                        prop_assert!(has_ssid, "a Connect without a stored SSID");
                        connecting = true;
                    }
                    Action::ApplyRadio(r) => {
                        if !has_ssid {
                            prop_assert_eq!(r, Radio::ApAndStation);
                        }
                        if radio_refused {
                            p.radio_refused(now);
                        } else {
                            p.radio_applied();
                        }
                    }
                    Action::Wait => {
                        // No busy loop: what the task sleeps to is ahead.
                        if let Some(due) = p.next_deadline_ms() {
                            prop_assert!(due > now, "deadline {} at {}", due, now);
                        }
                    }
                }
                if p.ap_up() {
                    prop_assert_eq!(p.radio(), Radio::ApAndStation);
                }
                if !has_ssid {
                    prop_assert_eq!(p.radio(), Radio::ApAndStation);
                }
            }
        }
    }
}

#[test]
fn missed_leaves_cannot_grow_the_client_count_past_the_radio_cap() {
    // A leave missed during a scan, then the rejoin seen, repeated: the count stays at the cap.
    let mut p = WifiPolicy::new(0, false);
    for _ in 0..10 {
        p.ap_client_joined();
    }
    assert_eq!(p.ap_clients(), config::wifi::AP_MAX_CLIENTS);
    p.ap_client_left();
    assert_eq!(p.ap_clients(), config::wifi::AP_MAX_CLIENTS - 1);
}

// The temporary access from the board (`m4-physical-recovery` design D2).

/// A configured unit with its station connected at `now`, radio applied.
fn connected(now: u64) -> WifiPolicy {
    let mut p = WifiPolicy::new(0, true);
    apply_radio(&mut p, 0, Radio::StationOnly);
    assert_eq!(p.poll(0), Action::Connect);
    p.station_connected(now);
    p
}

/// The board asks at `now`; the radio takes the access point and the station reconnects.
fn open_and_reconnect(p: &mut WifiPolicy, now: u64) {
    assert!(p.open_ap_window(now, now));
    apply_radio(p, now, Radio::ApAndStation);
    assert_eq!(p.poll(now), Action::Connect);
    p.station_connected(now + 1_000);
}

/// Nothing is due just before `end`, and the access point stops at `end`.
fn closes_at(p: &mut WifiPolicy, end: u64) {
    assert_eq!(p.poll(end - 1), Action::Wait);
    assert_eq!(p.next_deadline_ms(), Some(end));
    apply_radio(p, end, Radio::StationOnly);
}

#[test]
fn scenario_physical_access_with_the_station_connected() {
    let mut p = connected(100);
    assert!(p.open_ap_window(10_000, 10_000));
    // The mode change drops the station: it reconnects at once, and the access point stays.
    assert!(!p.station_up());
    apply_radio(&mut p, 10_000, Radio::ApAndStation);
    assert_eq!(p.poll(10_000), Action::Connect);
    p.station_connected(12_000);
    assert!(p.station_up() && p.ap_up());
    closes_at(&mut p, 10_000 + AP_WINDOW_MS);
}

#[test]
fn scenario_expiry_with_a_healthy_station() {
    let mut p = connected(100);
    open_and_reconnect(&mut p, 10_000);
    // Another request 250 s later moves the end; the radio is left as it is.
    assert!(p.open_ap_window(260_000, 260_000));
    assert_eq!(p.poll(260_000), Action::Wait);
    assert!(p.station_up());
    assert_eq!(p.poll(10_000 + AP_WINDOW_MS), Action::Wait);
    p.ap_client_joined();
    closes_at(&mut p, 260_000 + AP_WINDOW_MS);
    // The station reconnects, and nothing restarts the unit.
    assert!(!p.station_up());
    assert_eq!(p.ap_clients(), 0);
    assert_eq!(p.restart_due_ms(), None);
    assert_eq!(p.poll(260_000 + AP_WINDOW_MS), Action::Connect);
    p.station_connected(262_000 + AP_WINDOW_MS);
    assert!(p.station_up() && !p.ap_up());
    assert_eq!(p.next_deadline_ms(), None);
}

#[test]
fn a_station_that_reconnects_inside_the_window_keeps_the_access_point() {
    let mut p = connected(100);
    open_and_reconnect(&mut p, 10_000);
    for loss in [20_000, 200_000] {
        p.station_failed(loss);
        assert_eq!(p.poll(loss), Action::Connect);
        p.station_connected(loss + 1_000);
        assert_eq!(p.poll(loss + 1_000), Action::Wait);
        assert!(p.ap_up() && p.station_up());
    }
}

#[test]
fn scenario_network_still_absent() {
    let mut p = connected(100);
    assert!(p.open_ap_window(10_000, 10_000));
    apply_radio(&mut p, 10_000, Radio::ApAndStation);
    let mut changes = Vec::new();
    let (starts, now) = run_failing(
        &mut p,
        10_000,
        10_000 + AP_WINDOW_MS + 30_000,
        500,
        &mut changes,
    );
    assert!(changes.is_empty(), "the access point stays up: {changes:?}");
    assert!(starts.len() > 10, "the station retries go on");
    // It stops once the station connects.
    let now = now.max(p.next_deadline_ms().unwrap());
    assert_eq!(p.poll(now), Action::Connect);
    p.station_connected(now + 500);
    apply_radio(&mut p, now + 500, Radio::StationOnly);
}

#[test]
fn scenario_no_stored_network() {
    let mut p = WifiPolicy::new(0, false);
    apply_radio(&mut p, 0, Radio::ApAndStation);
    assert!(p.open_ap_window(1_000, 1_000));
    assert_eq!(p.poll(1_000), Action::Wait, "no radio change");
    assert_eq!(p.next_deadline_ms(), Some(1_000 + AP_WINDOW_MS));
    assert_eq!(p.poll(1_000 + AP_WINDOW_MS), Action::Wait);
    assert!(p.ap_up());
    assert_eq!(
        p.next_deadline_ms(),
        None,
        "no busy loop on the ended window"
    );
}

#[test]
fn the_fallback_access_point_asked_again_from_the_board() {
    // The station has been absent for a minute: the access point is already up.
    let mut p = WifiPolicy::new(0, true);
    apply_radio(&mut p, 0, Radio::StationOnly);
    let mut changes = Vec::new();
    let (_, now) = run_failing(&mut p, 0, 70_000, 500, &mut changes);
    assert_eq!(changes, [(AP_FALLBACK_MS, Radio::ApAndStation)]);
    assert!(p.open_ap_window(now, now));
    let next = p.next_deadline_ms().unwrap().max(now);
    assert_eq!(p.poll(next), Action::Connect, "no radio change");
    // The station comes back inside the window: the access point stays until its end.
    p.station_connected(next + 500);
    assert!(p.ap_up() && p.station_up());
    closes_at(&mut p, now + AP_WINDOW_MS);
}

#[test]
fn scenario_end_during_an_upload_waits() {
    let mut p = connected(100);
    open_and_reconnect(&mut p, 10_000);
    let end = 10_000 + AP_WINDOW_MS;
    p.set_held(true);
    for now in [end, end + 1_000, end + 2_000] {
        assert_eq!(
            p.poll(now),
            Action::Wait,
            "the radio does not change at {now}"
        );
        // Looked at again a second later, never in a busy loop.
        assert_eq!(p.next_deadline_ms(), Some(now + 1_000));
        assert!(p.ap_up() && p.station_up());
    }
    // A loss and a reconnection under the hold keep the access point too.
    p.station_failed(end + 2_100);
    assert_eq!(p.poll(end + 2_100), Action::Connect);
    p.station_connected(end + 2_600);
    assert!(p.ap_up() && p.station_up());
    p.set_held(false);
    closes_at(&mut p, end + 3_000);
}

#[test]
fn scenario_successful_setup_join_inside_the_window() {
    let mut p = connected(100);
    open_and_reconnect(&mut p, 10_000);
    let joined = 10_000 + 280_000;
    p.join_succeeded(joined);
    assert_eq!(p.poll(10_000 + AP_WINDOW_MS), Action::Wait);
    assert!(p.ap_up() && p.station_up(), "kept until the setup restart");
    let due = joined + SETUP_RESTART_MS;
    assert_eq!(p.restart_due_ms(), Some(due));
    assert_eq!(p.next_deadline_ms(), Some(due));
    assert!(p.take_restart_due(due, false).is_some());
}

#[test]
fn a_request_that_waited_too_long_is_dropped() {
    let mut p = connected(100);
    let now = 100_000;
    assert!(!p.open_ap_window(now - ACCESS_REQUEST_MAX_AGE_MS - 1, now));
    assert_eq!(p.poll(now), Action::Wait);
    assert!(p.station_up() && !p.ap_up());
    assert_eq!(p.next_deadline_ms(), None);
    assert!(p.open_ap_window(now - ACCESS_REQUEST_MAX_AGE_MS, now));
    // From the time it is applied, not from the time it was asked.
    apply_radio(&mut p, now, Radio::ApAndStation);
    assert_eq!(p.poll(now), Action::Connect);
    p.station_connected(now);
    closes_at(&mut p, now + AP_WINDOW_MS);
}

#[test]
fn a_refused_radio_restores_the_station_and_drops_the_request() {
    let mut p = connected(100);
    assert!(p.open_ap_window(10_000, 10_000));
    assert_eq!(p.poll(10_000), Action::ApplyRadio(Radio::ApAndStation));
    assert!(p.radio_refused(10_000), "a restore to apply at once");
    // The station's configuration is applied again although it was the last one applied: the
    // refusal left the driver stopped.
    apply_radio(&mut p, 10_000, Radio::StationOnly);
    assert_eq!(p.poll(10_000), Action::Connect);
    p.station_connected(11_000);
    assert!(p.station_up() && !p.ap_up());
    assert_eq!(p.next_deadline_ms(), None, "no window left");
    // A second refusal, of the restore, is the ordinary one.
    assert!(!p.radio_refused(12_000));
    assert_eq!(p.poll(12_000), Action::ApplyRadio(Radio::StationOnly));
}

/// The access point kept by a setup join outlives a refusal: it stays until the setup restart.
#[test]
fn a_refused_radio_after_a_setup_join_keeps_the_access_point() {
    let mut p = connected(0);
    open_and_reconnect(&mut p, 10_000);
    p.join_succeeded(20_000);
    p.radio_unapplied();
    assert_eq!(p.poll(20_000), Action::ApplyRadio(Radio::ApAndStation));
    assert!(!p.radio_refused(20_000));
    assert_eq!(p.poll(20_000), Action::ApplyRadio(Radio::ApAndStation));
    assert_eq!(p.restart_due_ms(), Some(20_000 + SETUP_RESTART_MS));
}

#[test]
fn the_times_of_the_spec() {
    assert_eq!(AP_WINDOW_MS, 300_000);
    assert_eq!(ACCESS_REQUEST_MAX_AGE_MS, 30_000);
}

#[test]
fn a_refused_radio_without_a_stored_network_is_asked_again() {
    let mut p = WifiPolicy::new(0, false);
    assert!(p.open_ap_window(0, 0));
    assert!(!p.radio_refused(0));
    assert_eq!(p.poll(5_000), Action::ApplyRadio(Radio::ApAndStation));
}

#[test]
fn the_window_length_of_a_test_image_is_never_longer() {
    let mut p = connected(100);
    p.set_ap_window_ms(5_000);
    open_and_reconnect(&mut p, 10_000);
    closes_at(&mut p, 15_000);
    p.set_ap_window_ms(u64::MAX);
    assert!(p.open_ap_window(20_000, 20_000));
    assert_eq!(p.next_deadline_ms(), Some(0));
    apply_radio(&mut p, 20_000, Radio::ApAndStation);
    assert_eq!(p.poll(20_000), Action::Connect);
    p.station_connected(20_000);
    assert_eq!(p.next_deadline_ms(), Some(20_000 + AP_WINDOW_MS));
}
