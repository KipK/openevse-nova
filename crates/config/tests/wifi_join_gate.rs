//! L1: the join's admission beside the scan gate, its mailbox (change `m1-setup-network`, design
//! D5 "Admission", R4, task 2.1) and the policy's part of a join (task 2.2: `setup_joined`,
//! `join_failed`, the unattended restart), with the time injected.
use config::wifi::{
    Action, Activity, Admission, JoinMailbox, JoinReason, JoinState, JoinStatus, Radio, ScanEnd,
    ScanGate, Take, TakeState, WifiPolicy, SCAN_BOUND_MS, SCAN_COOLDOWN_MS, SCAN_SPACING_MS,
    SETUP_RESTART_MS, TAKE_HISTORY,
};
use config::Secret;
use proptest::prelude::*;

fn psk(s: &str) -> Secret<63> {
    Secret::from_bytes(s.as_bytes()).expect("fits")
}

fn mailbox_idle() -> JoinMailbox {
    let mut m = JoinMailbox::new();
    m.publish_idle(true);
    m
}

// ---- 2.1 admission ----

#[test]
fn scenario_join_busy_while_something_runs() {
    let mut g = ScanGate::new();
    assert!(g.join_idle(0));
    // A scan runs.
    assert_eq!(g.admit(0), Admission::Run);
    assert!(!g.join_idle(10));
    assert_eq!(g.admit_join(10), Admission::Busy);
    g.scan_ended(500, ScanEnd::Result);
    // A join runs: a second join and a scan are refused at once.
    assert_eq!(g.admit_join(600), Admission::Run);
    assert_eq!(g.activity(), Activity::Joining);
    assert_eq!(g.admit_join(601), Admission::Busy);
    assert_eq!(g.admit(10_000), Admission::Busy);
    g.join_ended();
    assert_eq!(g.activity(), Activity::Idle);
    // A station attempt, and a radio retry.
    g.connect_started();
    assert_eq!(g.admit_join(20_000), Admission::Busy);
    g.connect_ended();
    g.radio_retry_started();
    assert_eq!(g.admit_join(20_000), Admission::Busy);
    g.radio_retry_ended();
    assert_eq!(g.admit_join(20_000), Admission::Run);
}

#[test]
fn scenario_join_right_after_a_completed_scan() {
    // The 3 s scan spacing does not refuse a join (R4).
    let mut g = ScanGate::new();
    assert_eq!(g.admit(1_000), Admission::Run);
    assert_eq!(
        g.scan_ended(1_500, ScanEnd::Result),
        config::wifi::ScanVerdict::Reply
    );
    assert!(!g.is_idle(2_500), "the scan spacing still holds scans back");
    assert!(g.join_idle(2_500));
    assert_eq!(g.admit_join(2_500), Admission::Run);
    // ... and the join does not leave the spacing short: a scan waits for the join.
    g.join_ended();
    assert!(g.is_idle(1_500 + SCAN_SPACING_MS));
}

#[test]
fn scenario_join_inside_the_scan_cooldown() {
    // I16: the driver may still be scanning for 10 s after a scan timed out.
    let mut g = ScanGate::new();
    assert_eq!(g.admit(0), Admission::Run);
    g.scan_ended(SCAN_BOUND_MS, ScanEnd::TimedOut);
    let end = SCAN_BOUND_MS + SCAN_COOLDOWN_MS;
    for t in [SCAN_BOUND_MS, SCAN_BOUND_MS + 1, end - 1] {
        assert!(!g.join_idle(t), "{t}");
        assert_eq!(g.admit_join(t), Admission::Busy, "{t}");
        assert_eq!(g.activity(), Activity::Idle, "a refusal changes nothing");
    }
    assert_eq!(g.join_next_deadline_ms(SCAN_BOUND_MS), Some(end));
    assert!(g.join_idle(end));
    assert_eq!(g.join_next_deadline_ms(end), None);
    assert_eq!(g.admit_join(end), Admission::Run);
}

#[test]
fn scenario_join_after_an_instant_empty_scan_result() {
    // The leftover of a dropped scan starts the cool-down too.
    let mut g = ScanGate::new();
    assert_eq!(g.admit(7_000), Admission::Run);
    g.scan_ended(7_000, ScanEnd::Result);
    assert_eq!(g.admit_join(7_001), Admission::Busy);
    assert_eq!(g.admit_join(7_000 + SCAN_COOLDOWN_MS), Admission::Run);
}

// ---- 2.1 numbering and the hand-off ----

#[test]
fn scenario_join_requests_are_numbered() {
    let mut m = JoinMailbox::new();
    // Starts busy.
    assert_eq!(
        m.submit(false, b"Home", Some(b"password1".as_slice())),
        None
    );
    m.publish_idle(true);
    let mut g = ScanGate::new();
    let current = psk("");
    let mut cur_ssid = config::wifi::Ssid::new();
    let mut cur_psk = psk("");
    for expect in 1u32..4 {
        let n = m
            .submit(false, b"Home", Some(b"password1".as_slice()))
            .expect("submitted");
        assert_eq!(n, expect);
        assert_eq!(m.take_state(n), TakeState::Waiting);
        // One outstanding at a time.
        assert_eq!(
            m.submit(true, b"Other", Some(b"password2".as_slice())),
            None
        );
        assert_eq!(
            m.take_request(0, &mut g, b"", &current),
            Some(Take::Run {
                n,
                via_station: false
            })
        );
        assert_eq!(m.take_state(n), TakeState::Taken);
        assert_eq!(
            m.status(),
            Some(JoinStatus {
                n,
                state: JoinState::Joining
            })
        );
        m.finish_joined(&mut cur_ssid, &mut cur_psk);
        g.join_ended();
        // Taken and already ended: still taken (202), the outcome is in the status.
        assert_eq!(m.take_state(n), TakeState::Taken);
        assert_eq!(
            m.status(),
            Some(JoinStatus {
                n,
                state: JoinState::Joined
            })
        );
    }
}

#[test]
fn join_counter_wraps() {
    let mut m = JoinMailbox::starting_at(u32::MAX);
    m.publish_idle(true);
    assert_eq!(m.submit(false, b"A", Some(b"".as_slice())), Some(u32::MAX));
    assert!(m.withdraw(u32::MAX));
    assert_eq!(
        m.submit(false, b"A", Some(b"".as_slice())),
        Some(1),
        "0 is skipped"
    );
}

#[test]
fn scenario_join_withdrawn_before_the_take() {
    let mut m = mailbox_idle();
    let n = m
        .submit(true, b"Home", Some(b"password1".as_slice()))
        .unwrap();
    assert!(m.withdraw(n), "withdrawn: 503 busy, nothing runs");
    assert_eq!(m.take_state(n), TakeState::Gone);
    let mut g = ScanGate::new();
    assert_eq!(m.take_request(0, &mut g, b"", &psk("")), None);
    assert_eq!(g.activity(), Activity::Idle);
    // Taken: the withdrawal finds it running (202).
    let n = m
        .submit(true, b"Home", Some(b"password1".as_slice()))
        .unwrap();
    m.take_request(0, &mut g, b"", &psk("")).unwrap();
    assert!(!m.withdraw(n));
    assert_eq!(m.take_state(n), TakeState::Taken);
}

#[test]
fn scenario_join_taken_while_the_gate_is_busy() {
    let mut m = mailbox_idle();
    let mut g = ScanGate::new();
    assert_eq!(g.admit(0), Admission::Run); // a scan began after the flag was published
    let n = m
        .submit(false, b"Home", Some(b"password1".as_slice()))
        .unwrap();
    assert_eq!(
        m.take_request(1, &mut g, b"", &psk("")),
        Some(Take::Refused { n })
    );
    assert_eq!(m.take_state(n), TakeState::Busy);
    assert!(m.candidate().is_none());
    // A handler that never reads its refusal cannot hold the route: the next submit reclaims it.
    let n2 = m.submit(false, b"Home", Some(b"".as_slice())).unwrap();
    assert_ne!(n2, n, "numbers are not reused");
    // The reclaimed refusal is still a refusal for its handler (safety review 6.2 M1).
    assert_eq!(m.take_state(n), TakeState::Busy);
    // The refused request left no status.
    assert_eq!(m.status(), None);
}

#[test]
fn candidate_is_held_until_the_join_ends() {
    let mut m = mailbox_idle();
    let mut g = ScanGate::new();
    m.submit(false, b"Home", Some(b"password1".as_slice()))
        .unwrap();
    assert!(m.candidate().is_none(), "not taken yet");
    m.take_request(0, &mut g, b"Old", &psk("oldpassword"))
        .unwrap();
    let (ssid, p) = m.candidate().unwrap();
    assert_eq!((ssid, p.expose()), (&b"Home"[..], &b"password1"[..]));
    m.finish_unknown();
    assert!(m.candidate().is_none());
    // No outcome for a lost verdict: the status stays `joining`.
    assert_eq!(m.status().unwrap().state, JoinState::Joining);
}

#[test]
fn overlong_ssid_is_not_submitted() {
    let mut m = mailbox_idle();
    assert_eq!(m.submit(false, &[b'a'; 33], Some(b"".as_slice())), None);
    assert!(m.submit(false, &[b'a'; 32], Some(b"".as_slice())).is_some());
}

#[test]
fn secret_wipe_empties() {
    let mut s = psk("password1");
    s.wipe();
    assert!(!s.is_set());
    assert!(s.expose().is_empty());
}

#[test]
fn scenario_join_state_reasons_are_distinct() {
    let all = [
        JoinReason::NotFound,
        JoinReason::WrongPassword,
        JoinReason::NoAddress,
        JoinReason::NotSaved,
        JoinReason::Failed,
    ];
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

// ---- 2.2 policy ----

fn up_policy(ssid: bool, ap: bool) -> WifiPolicy {
    let mut p = WifiPolicy::new(0, ssid);
    let want = if ap {
        Radio::ApAndStation
    } else {
        Radio::StationOnly
    };
    assert_eq!(p.poll(0), Action::ApplyRadio(want));
    p.radio_applied();
    p
}

#[test]
fn scenario_access_point_kept_after_a_setup_join() {
    // A fresh unit: access point and idle station, no SSID.
    let mut p = up_policy(false, true);
    assert!(p.ap_up());
    p.ap_client_joined();
    p.join_succeeded(10_000);
    assert!(p.station_up());
    assert!(p.ap_up(), "the access point stays up beside the station");
    assert_eq!(p.radio(), Radio::ApAndStation);
    assert_eq!(p.restart_due_ms(), Some(10_000 + SETUP_RESTART_MS));
    // A normal association afterwards does not drop the access point either.
    p.station_failed(20_000);
    assert_eq!(p.poll(20_000), Action::Connect);
    p.station_connected(21_000);
    assert!(p.ap_up());
    assert_eq!(p.radio(), Radio::ApAndStation);
    assert!(p.station_up());
}

#[test]
fn scenario_station_side_join_needs_no_restart() {
    let mut p = up_policy(true, false);
    assert_eq!(p.poll(0), Action::Connect);
    p.station_connected(500);
    assert!(p.station_up());
    p.join_succeeded(50_000);
    assert!(p.station_up());
    assert_eq!(p.radio(), Radio::StationOnly);
    assert_eq!(p.restart_due_ms(), None);
    assert!(p.take_restart_due(u64::MAX, false).is_none());
}

#[test]
fn scenario_stored_network_retries_unchanged() {
    // A configured unit whose network is unreachable: attempts fail, then a join fails.
    let mut p = up_policy(true, false);
    assert_eq!(p.poll(0), Action::Connect);
    p.station_failed(3_000);
    assert_eq!(p.poll(3_000), Action::Wait);
    let due = p.next_deadline_ms();
    // The join runs from 3.5 s to 20 s and fails; the station was not up.
    p.join_failed(20_000, false);
    assert_eq!(p.next_deadline_ms(), due);
    assert_eq!(p.restart_due_ms(), None);
    // The time had passed: at once.
    assert_eq!(p.poll(20_000), Action::Connect);
}

#[test]
fn scenario_failed_join_of_a_station_that_was_up() {
    let mut p = up_policy(true, false);
    p.poll(0);
    p.station_connected(100);
    p.join_failed(40_000, true);
    assert!(!p.station_up());
    assert_eq!(p.poll(40_000), Action::Connect, "reconnects at once");
    p.station_failed(41_000);
    // The fallback access point is due 60 s after the loss, at 100,000.
    let mut now = 41_000;
    let ap_at = loop {
        match p.poll(now) {
            Action::Connect => {
                now += 1_000;
                p.station_failed(now);
            }
            Action::ApplyRadio(Radio::ApAndStation) => break now,
            Action::ApplyRadio(r) => panic!("{r:?}"),
            Action::Wait => now = p.next_deadline_ms().unwrap().max(now + 1),
        }
    };
    assert_eq!(ap_at, 100_000);
}

#[test]
fn scenario_nobody_finishes_the_setup() {
    let mut p = up_policy(false, true);
    p.setup_joined(1_000);
    assert!(p
        .take_restart_due(1_000 + SETUP_RESTART_MS - 1, false)
        .is_none());
    assert!(p
        .take_restart_due(1_000 + SETUP_RESTART_MS, false)
        .is_some());
    assert!(
        p.take_restart_due(1_000 + SETUP_RESTART_MS + 1, false)
            .is_none(),
        "only once"
    );
    assert_eq!(p.restart_due_ms(), None);
}

#[test]
fn scenario_restart_requested_earlier() {
    let mut p = up_policy(false, true);
    p.setup_joined(0);
    // The installer's restart at 40 s: the timed one is gone.
    p.restart_requested();
    assert!(p.take_restart_due(SETUP_RESTART_MS, false).is_none());
    // The deadline is RAM: a fresh policy after the restart has none.
    let fresh = WifiPolicy::new(0, true);
    assert_eq!(fresh.restart_due_ms(), None);
}

#[test]
fn scenario_update_running_at_the_deadline() {
    let mut p = up_policy(false, true);
    p.setup_joined(0);
    // The update runs from 200 s to 420.5 s: looked at every second meanwhile, never let through.
    let ends = 420_500;
    let mut now = SETUP_RESTART_MS;
    while now < ends {
        assert!(p.take_restart_due(now, true).is_none());
        assert_eq!(p.next_deadline_ms(), Some(now + 1_000));
        now += 1_000;
    }
    // It failed: the restart is asked for within 2 s, once.
    assert!(now - ends < 2_000);
    assert!(p.take_restart_due(now, false).is_some());
    assert!(p.take_restart_due(now + 1_000, false).is_none());
    assert_eq!(p.restart_due_ms(), None);
}

#[test]
fn a_restart_asked_after_the_switch_replaces_the_one_that_waits() {
    let mut p = up_policy(false, true);
    p.setup_joined(0);
    assert!(p.take_restart_due(SETUP_RESTART_MS, true).is_none());
    p.restart_requested();
    assert!(p.take_restart_due(u64::MAX, false).is_none());
}

#[test]
fn an_update_before_the_deadline_does_not_move_it() {
    let mut p = up_policy(false, true);
    p.setup_joined(0);
    assert!(p.take_restart_due(SETUP_RESTART_MS - 1, true).is_none());
    assert_eq!(p.restart_due_ms(), Some(SETUP_RESTART_MS));
}

#[test]
fn a_later_success_resets_the_deadline() {
    let mut p = up_policy(false, true);
    p.setup_joined(0);
    p.setup_joined(100_000);
    assert_eq!(p.restart_due_ms(), Some(100_000 + SETUP_RESTART_MS));
    p.join_succeeded(150_000);
    assert_eq!(p.restart_due_ms(), Some(150_000 + SETUP_RESTART_MS));
}

#[test]
fn a_failed_join_keeps_the_restart_deadline() {
    let mut p = up_policy(false, true);
    p.setup_joined(0);
    p.join_failed(60_000, true);
    assert_eq!(p.restart_due_ms(), Some(SETUP_RESTART_MS));
}

proptest! {
    // I10: a failed join leaves the next attempt time unchanged (as a scan does).
    #[test]
    fn failed_join_leaves_the_next_attempt_unchanged(
        fails in proptest::collection::vec(1u64..30_000, 0..12),
        clients in 0u16..3,
        join_ms in 0u64..70_000,
    ) {
        let mut p = WifiPolicy::new(0, true);
        let mut now = 0u64;
        let mut guard = 0;
        // Fail attempts until the script is used up, applying radio changes as they come.
        let mut script = fails.iter();
        while guard < 200 {
            guard += 1;
            match p.poll(now) {
                Action::ApplyRadio(_) => p.radio_applied(),
                Action::Connect => match script.next() {
                    Some(ms) => { now += ms; p.station_failed(now); }
                    None => { p.station_failed(now); break; }
                },
                Action::Wait => now = p.next_deadline_ms().unwrap_or(now).max(now + 1),
            }
        }
        for _ in 0..clients { p.ap_client_joined(); }
        let before = (p.next_deadline_ms(), p.radio(), p.restart_due_ms());
        p.join_failed(now + join_ms, false);
        prop_assert_eq!(before, (p.next_deadline_ms(), p.radio(), p.restart_due_ms()));
    }

    // I11: after a successful join with the access point up, one restart is due 300 s after
    // the last success; with it down, never.
    #[test]
    fn restart_due_once_after_the_last_success(
        joins in proptest::collection::vec(0u64..400_000, 1..6),
        ap in any::<bool>(),
    ) {
        let mut p = up_policy(!ap, ap);
        if !ap { p.poll(0); }
        let mut now = 0;
        for gap in &joins {
            now += gap;
            if p.take_restart_due(now, false).is_some() { prop_assert!(ap); }
            p.join_succeeded(now);
            if ap {
                prop_assert_eq!(p.restart_due_ms(), Some(now + SETUP_RESTART_MS));
            } else {
                prop_assert_eq!(p.restart_due_ms(), None);
            }
        }
        if ap {
            prop_assert!(p.take_restart_due(now + SETUP_RESTART_MS - 1, false).is_none());
            prop_assert!(p.take_restart_due(now + SETUP_RESTART_MS, false).is_some());
        }
        prop_assert!(p.take_restart_due(u64::MAX, false).is_none());
    }
}

#[test]
fn a_refused_slot_does_not_hold_the_route() {
    let mut m = mailbox_idle();
    let mut g = ScanGate::new();
    let n = m.submit(false, b"Other", None).unwrap();
    assert_eq!(
        m.take_request(0, &mut g, b"Home", &psk("homepass1")),
        Some(Take::Refused { n })
    );
    assert_eq!(m.take_state(n), TakeState::NeedsPsk);
    // Pending and running requests do hold it.
    let n2 = m.submit(false, b"Home", None).unwrap();
    assert_eq!(m.submit(false, b"Home", None), None);
    m.take_request(0, &mut g, b"Home", &psk("homepass1"))
        .unwrap();
    assert_eq!(m.submit(false, b"Home", None), None);
    assert_eq!(m.take_state(n2), TakeState::Taken);
    // A join that ended before its handler read: still taken (202).
    let mut cur_ssid = config::wifi::Ssid::new();
    let mut cur_psk = psk("");
    m.finish_joined(&mut cur_ssid, &mut cur_psk);
    assert_eq!(
        (cur_ssid.as_slice(), cur_psk.expose()),
        (&b"Home"[..], &b"homepass1"[..])
    );
    assert_eq!(m.take_state(n2), TakeState::Taken);
    assert!(!m.withdraw(n2), "nothing to withdraw: the join ran");
}

#[test]
fn join_numbers_start_at_1_and_skip_0() {
    let mut m = mailbox_idle();
    assert_eq!(m.submit(false, b"A", Some(b"".as_slice())), Some(1));
    let mut m = JoinMailbox::starting_at(0);
    m.publish_idle(true);
    assert_eq!(m.submit(false, b"A", Some(b"".as_slice())), Some(1));
    let mut m = JoinMailbox::starting_at(u32::MAX - 1);
    m.publish_idle(true);
    let mut seen = Vec::new();
    for _ in 0..4 {
        let n = m.submit(false, b"A", Some(b"".as_slice())).unwrap();
        assert!(m.withdraw(n), "withdrawn requests consume numbers too");
        seen.push(n);
    }
    assert_eq!(seen, [u32::MAX - 1, u32::MAX, 1, 2]);
}

#[test]
fn an_overlong_request_copies_nothing() {
    let mut m = mailbox_idle();
    assert_eq!(m.submit(false, b"A", Some([b'x'; 64].as_slice())), None);
    assert!(m.submit(false, b"A", Some([b'x'; 63].as_slice())).is_some());
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "during a join")]
fn an_attempt_during_a_join_is_a_bug() {
    let mut g = ScanGate::new();
    assert_eq!(g.admit_join(0), Admission::Run);
    g.connect_started();
}

#[test]
fn the_restart_deadline_wakes_the_task() {
    let mut p = up_policy(false, true);
    assert_eq!(p.next_deadline_ms(), None);
    p.setup_joined(1_000);
    assert_eq!(p.next_deadline_ms(), Some(1_000 + SETUP_RESTART_MS));
    assert!(p
        .take_restart_due(1_000 + SETUP_RESTART_MS, false)
        .is_some());
    assert_eq!(p.next_deadline_ms(), None);
}

proptest! {
    // I10, the station that was up: the link is reported lost, reconnects at once, and the
    // fallback access point is due 60 s later; the restart deadline is untouched.
    #[test]
    fn failed_join_of_a_connected_station_reconnects_at_once(
        up_at in 0u64..100_000, join_ms in 0u64..70_000, ap in any::<bool>(),
    ) {
        let mut p = up_policy(true, false);
        prop_assert_eq!(p.poll(0), Action::Connect);
        p.station_connected(up_at);
        prop_assert!(p.station_up());
        if ap { p.setup_joined(up_at); }
        let due = p.restart_due_ms();
        let now = up_at + join_ms;
        p.join_failed(now, true);
        prop_assert!(!p.station_up());
        prop_assert_eq!(p.poll(now), Action::Connect);
        prop_assert_eq!(p.restart_due_ms(), due);
    }
}

// ---- group 3 glue support ----

/// Task 3.5: the test images' shorter restart delay applies to the joins that follow, and never
/// exceeds 300 s.
#[test]
fn the_setup_restart_delay_override() {
    let mut p = up_policy(false, true);
    p.set_setup_restart_ms(10_000);
    p.join_succeeded(1_000);
    assert_eq!(p.restart_due_ms(), Some(11_000));
    assert!(p.take_restart_due(10_999, false).is_none());
    assert!(p.take_restart_due(11_000, false).is_some());
    p.set_setup_restart_ms(u64::MAX);
    p.join_succeeded(20_000);
    assert_eq!(p.restart_due_ms(), Some(20_000 + SETUP_RESTART_MS));
}

/// Task 3.4 (D5 step 7, S8): a join whose restore was refused has the radio applied again by the
/// next `poll`, and nothing else of the policy changes.
#[test]
fn a_refused_restore_is_applied_again() {
    let mut p = up_policy(true, false);
    assert_eq!(p.poll(0), Action::Connect);
    p.station_connected(500);
    p.join_failed(10_000, true);
    p.radio_unapplied();
    assert!(!p.ap_up());
    assert_eq!(p.poll(10_000), Action::ApplyRadio(Radio::StationOnly));
    p.radio_applied();
    assert_eq!(
        p.poll(10_000),
        Action::Connect,
        "the station reconnects at once"
    );
    // The access point's state follows the radio: unapplied, it is not reported up.
    let mut ap = up_policy(false, true);
    ap.radio_unapplied();
    assert!(!ap.ap_up());
    assert_eq!(ap.next_deadline_ms(), Some(0));
    assert_eq!(ap.poll(0), Action::ApplyRadio(Radio::ApAndStation));
}

// ---- safety review 6.2 M1: the take outcome outlives the slot ----

#[test]
fn scenario_refusal_reclaimed_before_its_handler_reads_it() {
    // Handler A submits without a password for another network; the task refuses it and the idle
    // flag stays up; handler B submits before A is polled, reclaiming the slot. A must still read
    // its refusal (422 `wifi_psk`), never a 202 for a join that did not run.
    let mut m = mailbox_idle();
    let mut g = ScanGate::new();
    let a = m.submit(false, b"Other", None).unwrap();
    assert_eq!(
        m.take_request(0, &mut g, b"Home", &psk("homepass1")),
        Some(Take::Refused { n: a })
    );
    let b = m
        .submit(false, b"Other", Some(b"password2".as_slice()))
        .unwrap();
    assert_eq!(m.take_state(a), TakeState::NeedsPsk);
    // B runs and even ends before A is polled: A's answer does not change, B's is 202.
    assert!(matches!(
        m.take_request(0, &mut g, b"Home", &psk("homepass1")),
        Some(Take::Run { .. })
    ));
    assert_eq!(m.take_state(a), TakeState::NeedsPsk);
    m.finish_failed(JoinReason::WrongPassword);
    g.join_ended();
    assert_eq!(m.take_state(a), TakeState::NeedsPsk);
    assert_eq!(m.take_state(b), TakeState::Taken);
    // A's late release and withdrawal touch nothing of B's.
    m.release(a);
    assert!(!m.withdraw(a));
    assert_eq!(m.take_state(b), TakeState::Taken);

    // The same for a refusal of the gate (503 `busy`).
    let mut scanning = ScanGate::new();
    assert_eq!(scanning.admit(0), Admission::Run);
    let c = m.submit(false, b"Home", Some(b"".as_slice())).unwrap();
    assert_eq!(
        m.take_request(0, &mut scanning, b"Home", &psk("homepass1")),
        Some(Take::Refused { n: c })
    );
    let d = m.submit(false, b"Home", Some(b"".as_slice())).unwrap();
    assert_eq!(m.take_state(c), TakeState::Busy);
    assert!(m.withdraw(d));
    assert_eq!(m.take_state(d), TakeState::Gone, "withdrawn: 503");
    assert_eq!(m.take_state(c), TakeState::Busy);
}

#[test]
fn take_outcomes_survive_the_counter_wrap() {
    let mut m = JoinMailbox::starting_at(u32::MAX - 1);
    m.publish_idle(true);
    let mut g = ScanGate::new();
    let mut ssid = config::wifi::Ssid::new();
    let mut pw = psk("");
    let taken = m.submit(false, b"A", Some(b"".as_slice())).unwrap();
    m.take_request(0, &mut g, b"", &psk("")).unwrap();
    m.finish_joined(&mut ssid, &mut pw);
    g.join_ended();
    let refused = m.submit(false, b"B", None).unwrap();
    m.take_request(0, &mut g, b"A", &psk("")).unwrap();
    let withdrawn = m.submit(false, b"A", None).unwrap();
    assert!(m.withdraw(withdrawn));
    let latest = m.submit(false, b"A", None).unwrap();
    assert_eq!(
        [taken, refused, withdrawn, latest],
        [u32::MAX - 1, u32::MAX, 1, 2]
    );
    assert_eq!(m.take_state(taken), TakeState::Taken);
    assert_eq!(m.take_state(refused), TakeState::NeedsPsk);
    assert_eq!(m.take_state(withdrawn), TakeState::Gone);
    assert_eq!(m.take_state(latest), TakeState::Waiting);
}

#[test]
fn an_outcome_older_than_the_history_is_gone() {
    let mut m = mailbox_idle();
    let mut g = ScanGate::new();
    let mut ssid = config::wifi::Ssid::new();
    let mut pw = psk("");
    let first = m.submit(false, b"A", Some(b"".as_slice())).unwrap();
    m.take_request(0, &mut g, b"", &psk("")).unwrap();
    m.finish_joined(&mut ssid, &mut pw);
    g.join_ended();
    for _ in 1..TAKE_HISTORY {
        let n = m.submit(false, b"A", None).unwrap();
        assert!(m.withdraw(n));
    }
    assert_eq!(m.take_state(first), TakeState::Taken, "the oldest kept");
    let n = m.submit(false, b"A", None).unwrap();
    assert!(m.withdraw(n));
    assert_eq!(m.take_state(first), TakeState::Gone, "forgotten: 503");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Pending,
    Taken,
    NeedsPsk,
    Busy,
    Withdrawn,
}

proptest! {
    // Safety review 6.2 M1: a handler reads `Taken` (202) only for a number the task took, and
    // a refusal only as the task gave it, across reclaims, ends, withdrawals and releases by
    // other handlers in any order; exact for the TAKE_HISTORY latest numbers, `Gone` (503)
    // beyond.
    #[test]
    fn take_state_reports_only_what_happened(
        start in prop_oneof![Just(1u32), Just(u32::MAX - 20), any::<u32>()],
        ops in proptest::collection::vec((0u8..7, any::<u8>()), 1..150),
    ) {
        let mut m = JoinMailbox::starting_at(start);
        m.publish_idle(true);
        let mut g = ScanGate::new();
        let mut scanning = ScanGate::new();
        prop_assert_eq!(scanning.admit(0), Admission::Run);
        let mut cur_ssid = config::wifi::Ssid::from_slice(b"Home").unwrap();
        let mut cur_psk = psk("homepass1");
        // Every number issued, in order: (n, fate, password given, SSID).
        let mut issued: Vec<(u32, Fate, bool, &'static [u8])> = Vec::new();
        // The number whose request still sits in the slot, and the running one.
        let mut in_slot: Option<u32> = None;
        let mut running: Option<u32> = None;
        for (op, arg) in ops {
            let pending = issued.iter().position(|e| e.1 == Fate::Pending);
            match op {
                0 => {
                    let given = arg & 1 == 0;
                    let ssid: &'static [u8] = if arg & 2 == 0 { b"Home" } else { b"Other" };
                    let got = m.submit(false, ssid, given.then_some(b"password1".as_slice()));
                    prop_assert_eq!(got.is_some(), pending.is_none() && running.is_none());
                    if let Some(n) = got {
                        issued.push((n, Fate::Pending, given, ssid));
                        in_slot = Some(n);
                    }
                }
                1 | 2 => {
                    let gate = if op == 1 { &mut g } else { &mut scanning };
                    let take = m.take_request(0, gate, &cur_ssid, &cur_psk);
                    match pending {
                        None => prop_assert_eq!(take, None),
                        Some(i) => {
                            let (n, _, given, ssid) = issued[i];
                            let fate = if !given && ssid != cur_ssid.as_slice() {
                                Fate::NeedsPsk
                            } else if op == 2 {
                                Fate::Busy
                            } else {
                                Fate::Taken
                            };
                            if fate == Fate::Taken {
                                prop_assert_eq!(take, Some(Take::Run { n, via_station: false }));
                                running = Some(n);
                            } else {
                                prop_assert_eq!(take, Some(Take::Refused { n }));
                            }
                            issued[i].1 = fate;
                        }
                    }
                }
                3 => {
                    if running.take().is_some() {
                        match arg % 3 {
                            0 => m.finish_joined(&mut cur_ssid, &mut cur_psk),
                            1 => m.finish_failed(JoinReason::NotFound),
                            _ => m.finish_unknown(),
                        }
                        g.join_ended();
                        in_slot = None;
                    }
                }
                4 | 5 => {
                    if issued.is_empty() { continue; }
                    let i = usize::from(arg) % issued.len();
                    let n = issued[i].0;
                    let here = in_slot == Some(n)
                        && matches!(issued[i].1, Fate::Pending | Fate::NeedsPsk | Fate::Busy);
                    if op == 4 {
                        prop_assert_eq!(m.withdraw(n), here);
                        if here && issued[i].1 == Fate::Pending { issued[i].1 = Fate::Withdrawn; }
                    } else {
                        m.release(n);
                    }
                    let refused = matches!(issued[i].1, Fate::NeedsPsk | Fate::Busy);
                    if here && (op == 4 || refused) { in_slot = None; }
                }
                _ => {}
            }
            for (age, (n, fate, _, _)) in issued.iter().rev().enumerate() {
                let expected = if age >= TAKE_HISTORY as usize {
                    TakeState::Gone
                } else {
                    match fate {
                        Fate::Pending => TakeState::Waiting,
                        Fate::Taken => TakeState::Taken,
                        Fate::NeedsPsk => TakeState::NeedsPsk,
                        Fate::Busy => TakeState::Busy,
                        Fate::Withdrawn => TakeState::Gone,
                    }
                };
                prop_assert_eq!(m.take_state(*n), expected, "n {} age {}", n, age);
            }
        }
    }
}
