//! L1: the Wi-Fi link policy (design D10, task 4.1, spec `network`), driven the way the firmware's
//! `wifi` task drives it.
use config::wifi::{
    Action, Radio, WifiPolicy, AP_FALLBACK_MS, STA_AP_CLIENT_RETRY_MS, STA_BACKOFF_MAX_MS,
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
                    _ => {}
                }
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
                        if !radio_refused {
                            p.radio_applied();
                        }
                    }
                    Action::Wait => {}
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
