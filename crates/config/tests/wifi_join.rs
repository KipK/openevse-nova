//! L1: the live Wi-Fi join (change `m1-setup-network`, design D5, task 2.3): the sans-IO driver,
//! the mailbox and the policy driven by a model of the glue (radio, store, PUT lock) with a
//! virtual clock, the way the `wifi` task will drive them.
use config::wifi::{
    ConnectFailure, JoinDriver, JoinEnd, JoinMailbox, JoinReason, JoinState, JoinStep, Radio,
    ScanGate, Ssid, StageTry, Take, TakeState, WifiPolicy, JOIN_ADDRESS_TIMEOUT_MS,
    JOIN_CONNECT_TIMEOUT_MS, JOIN_DISCONNECT_MS, JOIN_GRACE_MS, JOIN_LOCK_WINDOW_MS,
    JOIN_OUTCOME_BOUND_MS, JOIN_VERDICT_TIMEOUT_MS, SETUP_RESTART_MS,
};
use config::Secret;
use proptest::prelude::*;

fn psk(s: &str) -> Secret<63> {
    Secret::from_bytes(s.as_bytes()).expect("fits")
}

/// What the model glue does at each step: how long it takes (`None`: never) and what it gives.
#[derive(Clone, Debug)]
struct Script {
    disconnect_ms: u64,
    config_ok: bool,
    connect_ms: u64,
    connect: Result<(), ConnectFailure>,
    address_ms: Option<u64>,
    /// One entry per staging attempt (the last repeats): the time the attempt takes (the lock
    /// wait) and its result.
    stages: Vec<(u64, StageTry)>,
    verdict_ms: Option<u64>,
    written: bool,
    /// The station's address of the previous network never clears (the network stack did not see
    /// the link change, M1): the disconnect never ends and no address is accepted.
    stale_address: bool,
}

impl Script {
    /// A join that works: associated in 0.6 s, address at once, store at once.
    fn good() -> Self {
        Script {
            disconnect_ms: 50,
            config_ok: true,
            connect_ms: 600,
            connect: Ok(()),
            address_ms: Some(200),
            stages: vec![(0, StageTry::Staged)],
            verdict_ms: Some(80),
            written: true,
            stale_address: false,
        }
    }
}

/// The records of a run.
#[derive(Debug, Default)]
struct Run {
    started_ms: u64,
    ended_ms: u64,
    end: Option<JoinEnd>,
    /// Time of each radio-touching step.
    radio_steps: Vec<(u64, JoinStep)>,
    /// `(association, address)` as they were at each `Stage` step.
    stage_steps: Vec<(bool, bool)>,
    stage_attempts: usize,
    staged: usize,
    resets: usize,
    verdict_saw_stale: bool,
    /// The password handed to `set_config` (the candidate's).
    config_psk: Option<Vec<u8>>,
    /// The station was associated to the candidate when the run ended.
    associated_at_end: bool,
}

/// The task: the gate, the mailbox, the driver, the policy and the radio and the record.
struct World {
    now: u64,
    gate: ScanGate,
    mailbox: JoinMailbox,
    driver: JoinDriver,
    policy: WifiPolicy,
    /// The task's own station credentials: loaded at boot or set by the last successful join.
    current: (Ssid, Secret<63>),
    /// The stored `system` record's network.
    record: (Vec<u8>, Vec<u8>),
    station_up: bool,
    /// A tie between an event and the driver's deadline goes to the event (else to the tick):
    /// the driver's own `now >= until` branches are then reached.
    tie_to_event: bool,
    /// The shared result slot of the store (an earlier PUT's verdict can land in it).
    result_slot: Option<bool>,
    /// The radio's configured network.
    radio_cfg: (Vec<u8>, Vec<u8>),
}

impl World {
    /// A configured unit on `ssid`, station connected, access point down (or up).
    fn new(ssid: &str, pass: &str, ap_up: bool) -> Self {
        let mut policy = WifiPolicy::new(0, true);
        if ap_up {
            // Station unreachable for 60 s: the fallback access point.
            let mut now = 0;
            while !policy.ap_up() {
                match policy.poll(now) {
                    config::wifi::Action::ApplyRadio(_) => policy.radio_applied(),
                    config::wifi::Action::Connect => {
                        now += 1_000;
                        policy.station_failed(now);
                    }
                    config::wifi::Action::Wait => {
                        now = policy.next_deadline_ms().expect("deadline").max(now + 1)
                    }
                }
            }
        } else {
            assert!(matches!(
                policy.poll(0),
                config::wifi::Action::ApplyRadio(_)
            ));
            policy.radio_applied();
            assert_eq!(policy.poll(0), config::wifi::Action::Connect);
            policy.station_connected(0);
        }
        let gate = ScanGate::new();
        let mut mailbox = JoinMailbox::new();
        mailbox.publish_idle(gate.join_idle(1_000));
        World {
            now: 1_000_000,
            gate,
            mailbox,
            driver: JoinDriver::new(),
            policy,
            current: (Ssid::from_slice(ssid.as_bytes()).unwrap(), psk(pass)),
            record: (ssid.as_bytes().to_vec(), pass.as_bytes().to_vec()),
            station_up: !ap_up,
            tie_to_event: false,
            result_slot: None,
            radio_cfg: (ssid.as_bytes().to_vec(), pass.as_bytes().to_vec()),
        }
    }

    /// Complete a step in `delay` ms (`None`: never), or at the driver's deadline if that comes
    /// first, the way the glue's timeout cuts an operation; a tie goes to the deadline.
    fn op(
        &mut self,
        delay: Option<u64>,
        f: impl FnOnce(&mut JoinDriver, u64) -> JoinStep,
    ) -> JoinStep {
        let done = delay.map(|d| self.now.saturating_add(d));
        match (self.driver.deadline_ms(), done) {
            (Some(dl), Some(t)) if t < dl || (self.tie_to_event && t == dl) => {
                self.now = t;
                f(&mut self.driver, t)
            }
            (Some(dl), _) => {
                self.now = self.now.max(dl);
                self.driver.tick(self.now)
            }
            (None, Some(t)) => {
                self.now = t;
                f(&mut self.driver, t)
            }
            (None, None) => panic!("a step that never ends and has no deadline"),
        }
    }

    /// Submit and take a request, then run the sequence to its end. `Err`: the take was refused.
    fn join(
        &mut self,
        via_station: bool,
        ssid: &[u8],
        given: Option<&[u8]>,
        s: &Script,
    ) -> Result<Run, TakeState> {
        self.mailbox.publish_idle(self.gate.join_idle(self.now));
        let n = self
            .mailbox
            .submit(via_station, ssid, given)
            .expect("the task is idle");
        let (cur_ssid, cur_psk) = (self.current.0.clone(), self.current.1.clone());
        let take = self
            .mailbox
            .take_request(self.now, &mut self.gate, &cur_ssid, &cur_psk)
            .expect("a request waits");
        match take {
            Take::Refused { n: m } => {
                assert_eq!(n, m);
                let why = self.mailbox.take_state(n);
                self.mailbox.release(n);
                return Err(why);
            }
            Take::Run {
                n: m,
                via_station: v,
            } => {
                assert_eq!((n, via_station), (m, v));
                assert_eq!(self.mailbox.take_state(n), TakeState::Taken);
            }
        }
        let mut run = Run {
            started_ms: self.now,
            ..Run::default()
        };
        let station_was_up = self.station_up;
        let mut assoc = false;
        let mut address = false;
        let mut attempt = 0usize;
        let mut step = self.driver.start(self.now, via_station, self.station_up);
        let end = loop {
            match step {
                JoinStep::Finish(end) => break end,
                JoinStep::Wait => step = self.op(None, |d, t| d.tick(t)),
                JoinStep::Disconnect => {
                    run.radio_steps.push((self.now, step));
                    self.station_up = false;
                    // The glue's disconnect ends once the address is gone, never with a stale one.
                    let done = (!s.stale_address).then_some(s.disconnect_ms);
                    step = self.op(done, |d, t| {
                        d.address_cleared();
                        d.disconnected(t)
                    });
                }
                JoinStep::SetCandidate => {
                    run.radio_steps.push((self.now, step));
                    let (ssid, pw) = self.mailbox.candidate().expect("candidate held");
                    run.config_psk = Some(pw.expose().to_vec());
                    self.radio_cfg = (ssid.to_vec(), pw.expose().to_vec());
                    let ok = s.config_ok;
                    // The glue looks at the address before the candidate's configuration.
                    if !s.stale_address {
                        self.driver.address_cleared();
                    }
                    step = self.op(Some(0), |d, t| d.config_set(t, ok));
                }
                JoinStep::Connect { timeout_ms } => {
                    run.radio_steps.push((self.now, step));
                    assert_eq!(timeout_ms, JOIN_CONNECT_TIMEOUT_MS);
                    let result = s.connect;
                    let in_time = s.connect_ms < timeout_ms;
                    step = self.op(Some(s.connect_ms), |d, t| match result {
                        Ok(()) => d.connected(t),
                        Err(f) => d.connect_failed(t, f),
                    });
                    assoc = result.is_ok() && in_time;
                }
                JoinStep::AwaitAddress { timeout_ms } => {
                    assert_eq!(timeout_ms, JOIN_ADDRESS_TIMEOUT_MS);
                    let found = s.address_ms.filter(|_| !s.stale_address);
                    let in_time = found.is_some_and(|a| a < timeout_ms);
                    step = self.op(found, |d, t| d.address_found(t));
                    address = in_time;
                }
                JoinStep::Stage { lock_window_ms } => {
                    run.stage_steps.push((assoc, address));
                    let (delay, mut result) = s.stages[attempt.min(s.stages.len() - 1)];
                    attempt += 1;
                    run.stage_attempts += 1;
                    let delay = delay.min(lock_window_ms);
                    if delay >= lock_window_ms {
                        result = StageTry::LockTimeout;
                    }
                    let before = self.now;
                    step = self.op(Some(delay), |d, t| d.stage_tried(t, result));
                    // The reset and the staging are one synchronous operation at the end of
                    // the attempt: whatever was delivered before is gone.
                    if self.now == before + delay && result != StageTry::LockTimeout {
                        run.resets += 1;
                        self.result_slot = None;
                        if result == StageTry::Staged {
                            run.staged += 1;
                        }
                    }
                    // Between two attempts an earlier PUT's verdict lands in the slot.
                    if step == JoinStep::Wait {
                        self.result_slot = Some(true);
                    }
                }
                JoinStep::AwaitVerdict { timeout_ms } => {
                    assert_eq!(timeout_ms, JOIN_VERDICT_TIMEOUT_MS);
                    run.verdict_saw_stale = self.result_slot.is_some();
                    let written = s.written;
                    step = self.op(s.verdict_ms, |d, t| d.verdict(t, written));
                }
            }
        };
        run.ended_ms = self.now;
        run.end = Some(end);
        run.associated_at_end = assoc;
        // The store, modelled on its own: the record becomes the candidate iff the write was
        // staged and is written, whatever the driver then concludes.
        if run.staged == 1 && s.written {
            let (ssid, pw) = self.mailbox.candidate().expect("held until the end");
            self.record = (ssid.to_vec(), pw.expose().to_vec());
        }
        self.finish(end, &mut run, station_was_up, assoc);
        Ok(run)
    }

    /// What the glue does with each end (D5 steps 6 and 7).
    fn finish(&mut self, end: JoinEnd, run: &mut Run, station_was_up: bool, assoc: bool) {
        match end {
            JoinEnd::Joined => {
                self.mailbox
                    .finish_joined(&mut self.current.0, &mut self.current.1);
                self.policy.join_succeeded(self.now);
                self.station_up = true;
            }
            JoinEnd::Failed {
                reason,
                station_was_up: was_up,
                associated,
            } => {
                assert_eq!((was_up, associated), (station_was_up, assoc));
                self.mailbox.finish_failed(reason);
                if associated {
                    run.associated_at_end = false;
                }
                self.radio_cfg = (self.current.0.to_vec(), self.current.1.expose().to_vec());
                self.policy.join_failed(self.now, station_was_up);
                self.station_up = false;
            }
            JoinEnd::RestartUnknown(_token) => self.mailbox.finish_unknown(),
        }
        self.gate.join_ended();
        assert!(self.mailbox.candidate().is_none(), "I13: candidate wiped");
    }
}

fn new_world() -> World {
    World::new("Home", "homepass1", false)
}

fn expect_failed(run: &Run, reason: JoinReason, was_up: bool) {
    assert!(
        matches!(
            run.end,
            Some(JoinEnd::Failed { reason: r, station_was_up: u, .. }) if r == reason && u == was_up
        ),
        "{:?}",
        run.end
    );
}

// ---- scenarios ----

#[test]
fn scenario_right_password() {
    let mut w = World::new("Old", "oldpass12", true);
    let run = w
        .join(
            false,
            b"Home",
            Some(b"homepass1".as_slice()),
            &Script::good(),
        )
        .unwrap();
    assert_eq!(run.end, Some(JoinEnd::Joined));
    assert_eq!(run.staged, 1);
    assert_eq!(w.record, (b"Home".to_vec(), b"homepass1".to_vec()));
    assert_eq!(w.current.0, b"Home");
    assert_eq!(w.mailbox.status().unwrap().state, JoinState::Joined);
    // The access point was up: kept, restart due 300 s later.
    assert!(w.policy.station_up() && w.policy.ap_up());
    assert_eq!(w.policy.restart_due_ms(), Some(w.now + SETUP_RESTART_MS));
    assert_eq!(w.gate.activity(), config::wifi::Activity::Idle);
}

#[test]
fn scenario_right_password_on_the_station_side() {
    let mut w = new_world();
    let run = w
        .join(
            true,
            b"Other",
            Some(b"otherpass".as_slice()),
            &Script::good(),
        )
        .unwrap();
    assert_eq!(run.end, Some(JoinEnd::Joined));
    assert_eq!(w.record.0, b"Other");
    assert_eq!(
        w.policy.restart_due_ms(),
        None,
        "no restart on the station side"
    );
    assert!(w.policy.station_up());
    assert_eq!(w.policy.radio(), Radio::StationOnly);
}

#[test]
fn scenario_wrong_password() {
    let mut w = World::new("Old", "oldpass12", true);
    let mut s = Script::good();
    s.connect_ms = 7_000;
    s.connect = Err(ConnectFailure::AuthenticationFailed);
    let run = w
        .join(false, b"Home", Some(b"wrongpass1".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::WrongPassword, false);
    assert_eq!(run.staged, 0);
    assert_eq!(run.stage_attempts, 0);
    assert_eq!(
        w.record,
        (b"Old".to_vec(), b"oldpass12".to_vec()),
        "nothing stored"
    );
    assert_eq!(
        w.radio_cfg,
        (b"Old".to_vec(), b"oldpass12".to_vec()),
        "previous restored"
    );
    assert_eq!(
        w.mailbox.status().unwrap().state,
        JoinState::Failed(JoinReason::WrongPassword)
    );
}

#[test]
fn scenario_network_not_in_range() {
    let mut w = new_world();
    let mut s = Script::good();
    s.connect_ms = 2_100;
    s.connect = Err(ConnectFailure::NoAccessPointFound);
    let run = w
        .join(false, b"Nowhere", Some(b"password1".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::NotFound, true);
    assert_eq!(w.record.0, b"Home");
}

#[test]
fn scenario_store_fails_after_association() {
    let mut w = new_world();
    let mut s = Script::good();
    s.written = false;
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::NotSaved, true);
    assert_eq!(run.staged, 1, "the write was staged and refused");
    assert_eq!(w.record.0, b"Home");
    assert_eq!(
        w.radio_cfg.0, b"Home",
        "back on the stored network, never the candidate"
    );
    assert!(!run.associated_at_end);
}

#[test]
fn scenario_wi_fi_join_write_refused() {
    // Spec `config`: the station joined the network and the write is refused: the stored network
    // is unchanged and the station returns to it.
    let mut w = World::new("Home", "homepass1", false);
    let mut s = Script::good();
    s.stages = vec![(0, StageTry::Refused)];
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::NotSaved, true);
    assert_eq!(run.staged, 0);
    assert_eq!(w.record, (b"Home".to_vec(), b"homepass1".to_vec()));
    assert_eq!(w.radio_cfg, (b"Home".to_vec(), b"homepass1".to_vec()));
    assert_eq!(w.current.0, b"Home");
    // And a write refused by the store after the staging.
    let mut s = Script::good();
    s.written = false;
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::NotSaved, false);
    assert_eq!(w.record.0, b"Home");
    assert_eq!(w.radio_cfg.0, b"Home");
}

#[test]
fn scenario_wrong_password_through_the_station() {
    let mut w = new_world();
    let mut s = Script::good();
    s.connect_ms = 6_700;
    s.connect = Err(ConnectFailure::AuthenticationFailed);
    let run = w
        .join(true, b"Other", Some(b"wrongpass1".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::WrongPassword, true);
    assert_eq!(w.record.0, b"Home");
    assert_eq!(w.radio_cfg.0, b"Home", "back on the network it was on");
    // The station that was up is reported lost: it reconnects at once.
    assert!(!w.policy.station_up());
    assert_eq!(w.policy.poll(w.now), config::wifi::Action::Connect);
}

#[test]
fn handshake_timeout_at_20_9_s_is_a_wrong_password() {
    // F33: esp-emu answers a wrong password with HandshakeTimeout after 20.9 s.
    let mut w = new_world();
    let mut s = Script::good();
    s.connect_ms = 20_900;
    s.connect = Err(ConnectFailure::HandshakeTimeout);
    let run = w
        .join(false, b"Other", Some(b"wrongpass1".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::WrongPassword, true);
    for f in [
        ConnectFailure::FourWayHandshakeTimeout,
        ConnectFailure::AuthenticationFailed,
    ] {
        assert_eq!(f.reason(), JoinReason::WrongPassword);
    }
    assert_eq!(
        ConnectFailure::NoAccessPointFound.reason(),
        JoinReason::NotFound
    );
    assert_eq!(ConnectFailure::Other.reason(), JoinReason::Failed);
}

#[test]
fn connect_pending_at_30_s_is_failed() {
    let mut w = new_world();
    let mut s = Script::good();
    s.connect_ms = 31_000;
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::Failed, true);
    assert_eq!(
        run.ended_ms - run.started_ms,
        s.disconnect_ms + JOIN_CONNECT_TIMEOUT_MS
    );
    // A success at exactly the bound is a timeout too (a tie goes to the bound).
    let mut s = Script::good();
    s.connect_ms = JOIN_CONNECT_TIMEOUT_MS;
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::Failed, false);
    // Just under it is a success.
    let mut s = Script::good();
    s.connect_ms = JOIN_CONNECT_TIMEOUT_MS - 1;
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    assert_eq!(run.end, Some(JoinEnd::Joined));
}

#[test]
fn no_address_in_15_s() {
    let mut w = new_world();
    let mut s = Script::good();
    s.address_ms = None;
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::NoAddress, true);
    assert_eq!(
        run.stage_attempts, 0,
        "I7: nothing stored without an address"
    );
    assert_eq!(
        run.ended_ms - run.started_ms,
        s.disconnect_ms + s.connect_ms + JOIN_ADDRESS_TIMEOUT_MS
    );
}

#[test]
fn config_refused_is_failed() {
    let mut w = new_world();
    let mut s = Script::good();
    s.config_ok = false;
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::Failed, true);
    assert!(run.stage_steps.is_empty());
}

#[test]
fn store_window_is_5_s_and_busy_is_retried() {
    // A manager Busy twice, then staged: one staging in the end, a reset before each attempt.
    let mut w = new_world();
    let mut s = Script::good();
    s.stages = vec![
        (0, StageTry::Busy),
        (0, StageTry::Busy),
        (0, StageTry::Staged),
    ];
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    assert_eq!(run.end, Some(JoinEnd::Joined));
    assert_eq!(run.stage_attempts, 3);
    assert_eq!(run.staged, 1, "exactly one staging per successful join");
    assert_eq!(
        run.resets, 3,
        "the result slot is reset before each attempt"
    );
    assert!(
        !run.verdict_saw_stale,
        "a stale verdict is never the join's"
    );
    // Busy for good: the window ends the retries, nothing is staged.
    let mut w = new_world();
    let mut s = Script::good();
    s.stages = vec![(0, StageTry::Busy)];
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::NotSaved, true);
    assert_eq!(run.staged, 0);
    assert!(run.ended_ms - run.started_ms <= s.connect_ms + 200 + JOIN_LOCK_WINDOW_MS);
    // A lock that is not obtained in the window.
    let mut w = new_world();
    let mut s = Script::good();
    s.stages = vec![(JOIN_LOCK_WINDOW_MS + 1, StageTry::Staged)];
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    expect_failed(&run, JoinReason::NotSaved, true);
    assert_eq!(run.staged, 0);
}

#[test]
fn scenario_store_verdict_lost() {
    let mut w = new_world();
    let mut s = Script::good();
    s.verdict_ms = None;
    s.written = true;
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    // No outcome, a restart, no restore: the radio is left as it is.
    assert!(matches!(run.end, Some(JoinEnd::RestartUnknown(_))));
    assert_eq!(w.mailbox.status().unwrap().state, JoinState::Joining);
    assert_eq!(
        w.radio_cfg.0, b"Other",
        "no restore: the record decides after the restart"
    );
    assert_eq!(run.staged, 1);
    assert_eq!(
        run.ended_ms - run.started_ms,
        s.disconnect_ms + s.connect_ms + 200 + JOIN_VERDICT_TIMEOUT_MS
    );
    // The wipe still happened (checked in `finish`), and the gate is free.
    assert_eq!(w.gate.activity(), config::wifi::Activity::Idle);
}

#[test]
fn verdict_at_the_bound_counts_as_lost() {
    let mut w = new_world();
    let mut s = Script::good();
    s.verdict_ms = Some(JOIN_VERDICT_TIMEOUT_MS);
    let run = w
        .join(false, b"Other", Some(b"otherpass".as_slice()), &s)
        .unwrap();
    assert!(matches!(run.end, Some(JoinEnd::RestartUnknown(_))));
}

// ---- I4: the grace ----

#[test]
fn through_the_station_nothing_touches_the_radio_before_1_s() {
    let mut d = JoinDriver::new();
    assert_eq!(d.start(5_000, true, true), JoinStep::Wait);
    assert_eq!(d.deadline_ms(), Some(5_000 + JOIN_GRACE_MS));
    assert_eq!(d.tick(5_000), JoinStep::Wait);
    assert_eq!(d.tick(5_999), JoinStep::Wait);
    // A stray event meanwhile moves nothing.
    assert_eq!(d.disconnected(5_500), JoinStep::Wait);
    assert_eq!(d.config_set(5_500, true), JoinStep::Wait);
    assert_eq!(d.tick(6_000), JoinStep::Disconnect);
}

#[test]
fn through_the_access_point_there_is_no_grace() {
    let mut d = JoinDriver::new();
    assert_eq!(d.start(5_000, false, true), JoinStep::Disconnect);
    let mut d = JoinDriver::new();
    assert_eq!(d.start(5_000, false, false), JoinStep::SetCandidate);
    // Through the station with the link already down: the grace holds, no disconnect after it.
    let mut d = JoinDriver::new();
    assert_eq!(d.start(5_000, true, false), JoinStep::Wait);
    assert_eq!(d.tick(6_000), JoinStep::SetCandidate);
}

#[test]
fn a_disconnect_that_never_returns_is_cut_at_2_s() {
    let mut d = JoinDriver::new();
    assert_eq!(d.start(0, false, true), JoinStep::Disconnect);
    assert_eq!(d.deadline_ms(), Some(2_000));
    assert_eq!(d.tick(1_999), JoinStep::Wait);
    // The station was seen without its address: the join goes on (else see M1 below).
    d.address_cleared();
    assert_eq!(d.tick(2_000), JoinStep::SetCandidate);
}

#[test]
fn stray_events_are_ignored() {
    let mut d = JoinDriver::new();
    assert_eq!(d.connected(0), JoinStep::Wait);
    assert_eq!(d.verdict(0, true), JoinStep::Wait);
    assert_eq!(d.stage_tried(0, StageTry::Staged), JoinStep::Wait);
    d.start(0, false, false);
    // Not yet connecting: an address or a verdict cannot skip steps (I7).
    assert_eq!(d.address_found(1), JoinStep::Wait);
    assert_eq!(d.verdict(1, true), JoinStep::Wait);
    assert!(matches!(d.config_set(2, true), JoinStep::Connect { .. }));
    assert_eq!(d.stage_tried(3, StageTry::Staged), JoinStep::Wait);
    assert_eq!(d.address_found(3), JoinStep::Wait);
}

// ---- I17: the stored password only for the stored SSID ----

#[test]
fn scenario_stored_password_is_not_offered_to_another_network() {
    let mut w = new_world();
    let err = w.join(false, b"Other", None, &Script::good()).unwrap_err();
    assert_eq!(err, TakeState::NeedsPsk);
    assert_eq!(w.gate.activity(), config::wifi::Activity::Idle);
    assert_eq!(w.mailbox.status(), None);
    // The stored SSID with no password: a rejoin with the stored password.
    let run = w.join(false, b"Home", None, &Script::good()).unwrap();
    assert_eq!(run.config_psk.as_deref(), Some(&b"homepass1"[..]));
    assert_eq!(run.end, Some(JoinEnd::Joined));
}

#[test]
fn scenario_join_completes_between_the_check_and_the_take() {
    // The handler checked "Home" against the stored SSID and submitted no password; another
    // join to "Other" then completed; the take must not hand Home's password to... either.
    let mut w = new_world();
    w.mailbox.publish_idle(true);
    let n = w.mailbox.submit(false, b"Home", None).unwrap();
    // The other join runs in between through the same slot machinery: stage it directly.
    w.current = (Ssid::from_slice(b"Other").unwrap(), psk("otherpass"));
    let cur = w.current.clone();
    let take = w.mailbox.take_request(w.now, &mut w.gate, &cur.0, &cur.1);
    assert_eq!(take, Some(Take::Refused { n }));
    assert_eq!(w.mailbox.take_state(n), TakeState::NeedsPsk);
    assert_eq!(w.gate.activity(), config::wifi::Activity::Idle);
    // And with an explicit password the take succeeds for any SSID.
    w.mailbox.release(n);
    w.mailbox
        .submit(false, b"Home", Some(b"homepass1".as_slice()))
        .unwrap();
    assert!(matches!(
        w.mailbox.take_request(w.now, &mut w.gate, &cur.0, &cur.1),
        Some(Take::Run { .. })
    ));
    let (ssid, pw) = w.mailbox.candidate().unwrap();
    assert_eq!((ssid, pw.expose()), (&b"Home"[..], &b"homepass1"[..]));
}

#[test]
fn open_network_has_an_empty_password() {
    let mut w = new_world();
    let run = w
        .join(false, b"Cafe", Some(b"".as_slice()), &Script::good())
        .unwrap();
    assert_eq!(run.config_psk.as_deref(), Some(&b""[..]));
    assert_eq!(run.end, Some(JoinEnd::Joined));
}

#[test]
fn the_candidate_is_wiped_at_every_end() {
    // `finish` in the model glue asserts it; here every kind of end is run.
    for case in 0..5 {
        let mut w = new_world();
        let mut s = Script::good();
        match case {
            0 => {}
            1 => s.connect = Err(ConnectFailure::Other),
            2 => s.written = false,
            3 => s.verdict_ms = None,
            _ => s.address_ms = None,
        }
        w.join(false, b"Other", Some(b"otherpass".as_slice()), &s)
            .unwrap();
        assert!(w.mailbox.candidate().is_none(), "case {case}");
        // The slot is free for the next request.
        w.mailbox.publish_idle(true);
        assert!(w
            .mailbox
            .submit(false, b"A", Some(b"".as_slice()))
            .is_some());
    }
}

// ---- properties over the driver ----

fn failure() -> impl Strategy<Value = ConnectFailure> {
    prop_oneof![
        Just(ConnectFailure::NoAccessPointFound),
        Just(ConnectFailure::AuthenticationFailed),
        Just(ConnectFailure::HandshakeTimeout),
        Just(ConnectFailure::FourWayHandshakeTimeout),
        Just(ConnectFailure::Other),
    ]
}

fn stage_try() -> impl Strategy<Value = StageTry> {
    prop_oneof![
        4 => Just(StageTry::Busy),
        3 => Just(StageTry::Staged),
        1 => Just(StageTry::Refused),
        1 => Just(StageTry::LockTimeout),
    ]
}

/// Delays around every bound, and a few huge ones.
fn delay(bound: u64) -> impl Strategy<Value = u64> {
    prop_oneof![
        3 => 0..bound,
        1 => Just(bound - 1),
        1 => Just(bound),
        1 => Just(bound + 1),
        1 => 0..(2 * bound),
    ]
}

fn script() -> impl Strategy<Value = Script> {
    (
        delay(JOIN_DISCONNECT_MS),
        any::<bool>(),
        delay(JOIN_CONNECT_TIMEOUT_MS),
        prop_oneof![Just(Ok(())), failure().prop_map(Err)],
        proptest::option::weighted(0.8, delay(JOIN_ADDRESS_TIMEOUT_MS)),
        proptest::collection::vec((delay(JOIN_LOCK_WINDOW_MS), stage_try()), 1..6),
        proptest::option::weighted(0.8, delay(JOIN_VERDICT_TIMEOUT_MS)),
        any::<bool>(),
        proptest::bool::weighted(0.15),
    )
        .prop_map(
            |(
                disconnect_ms,
                config_ok,
                connect_ms,
                connect,
                address_ms,
                stages,
                verdict_ms,
                written,
                stale_address,
            )| {
                Script {
                    disconnect_ms,
                    config_ok: config_ok || disconnect_ms % 7 != 0,
                    connect_ms,
                    connect,
                    address_ms,
                    stages,
                    verdict_ms,
                    written,
                    stale_address,
                }
            },
        )
}

const SSIDS: [&str; 3] = ["A", "B", "C"];
const PSKS: [&str; 3] = ["pass-A-111", "pass-B-222", ""];

proptest! {
    // I4, I7, I8, I11, I13, I17 and the S5 bound, over random step results and delays, Busy
    // sequences and verdict delays, across several joins in a row on one task.
    #[test]
    fn join_sequences_hold_the_invariants(
        ap_up in any::<bool>(),
        tie_to_event in any::<bool>(),
        joins in proptest::collection::vec(
            (any::<bool>(), 0usize..3, proptest::option::of(0usize..3), script(), 0u64..30_000),
            1..5,
        ),
    ) {
        let mut w = World::new("A", "pass-A-111", ap_up);
        w.tie_to_event = tie_to_event;
        for (via_station, ssid_i, psk_i, s, gap) in joins {
            w.now += gap;
            let ssid = SSIDS[ssid_i].as_bytes();
            let given = psk_i.map(|i| PSKS[i].as_bytes());
            let was = (w.current.0.clone(), w.current.1.clone());
            let was_up = w.station_up;
            let record_before = w.record.clone();
            let due_before = w.policy.restart_due_ms();
            let ap_before = w.policy.ap_up();

            let run = match w.join(via_station, ssid, given, &s) {
                Ok(run) => run,
                Err(why) => {
                    // I17: refused exactly when no password was given for another SSID.
                    prop_assert_eq!(why, TakeState::NeedsPsk);
                    prop_assert!(given.is_none() && ssid != was.0.as_slice());
                    prop_assert_eq!(&w.record, &record_before);
                    continue;
                }
            };
            let end = run.end.expect("every run ends");

            // S5: an outcome or a restart request within 63 s.
            prop_assert!(run.ended_ms - run.started_ms <= JOIN_OUTCOME_BOUND_MS);

            // I4: through the station nothing touches the radio before 1 s; on the access point
            // the first radio step is at the take.
            if let Some((t, _)) = run.radio_steps.first() {
                if via_station {
                    prop_assert!(*t >= run.started_ms + JOIN_GRACE_MS);
                } else {
                    prop_assert_eq!(*t, run.started_ms);
                }
            }

            // I7: a store is tried only after association and an address.
            for (assoc, addr) in &run.stage_steps { prop_assert!(*assoc && *addr); }
            // M1: an address never seen cleared is never taken for the candidate's.
            if s.stale_address { prop_assert!(run.stage_steps.is_empty()); }

            // I17: the password used is the one given, or the current one for the same SSID.
            if let Some(used) = &run.config_psk {
                match &given {
                    Some(g) => prop_assert_eq!(used.as_slice(), *g),
                    None => {
                        prop_assert_eq!(ssid, was.0.as_slice());
                        prop_assert_eq!(used.as_slice(), was.1.expose());
                    }
                }
            }

            // Staging at most once, and never read a stale verdict.
            prop_assert!(run.staged <= 1);
            prop_assert!(!run.verdict_saw_stale);

            // The driver's verdict against the store model, which is separate from it: the
            // record is the candidate iff the write was staged and written.
            let record_is_new = run.staged == 1 && s.written;
            match end {
                JoinEnd::Joined => {
                    // I8: stored and joined together, and only a written record is "joined".
                    prop_assert!(record_is_new);
                    prop_assert_eq!(&w.record.0, &ssid.to_vec());
                    prop_assert_eq!(w.current.0.as_slice(), w.record.0.as_slice());
                    prop_assert_eq!(w.mailbox.status().unwrap().state, JoinState::Joined);
                    // I11 (D6): the deadline is 300 s after this success, resetting an earlier one.
                    if ap_before {
                        prop_assert_eq!(w.policy.restart_due_ms(), Some(w.now + SETUP_RESTART_MS));
                    } else {
                        prop_assert_eq!(w.policy.restart_due_ms(), due_before);
                    }
                }
                JoinEnd::Failed { reason, station_was_up, .. } => {
                    // I8: never failed when the network got stored; the previous credentials
                    // are restored, never the candidate.
                    prop_assert!(!record_is_new);
                    prop_assert_eq!(station_was_up, was_up);
                    prop_assert_eq!(&w.record, &record_before);
                    prop_assert_eq!(w.radio_cfg.0.as_slice(), was.0.as_slice());
                    prop_assert_eq!(w.radio_cfg.1.as_slice(), was.1.expose());
                    prop_assert_eq!(w.mailbox.status().unwrap().state, JoinState::Failed(reason));
                    prop_assert_eq!(w.policy.restart_due_ms(), due_before);
                }
                JoinEnd::RestartUnknown(_) => {
                    // No outcome, no restore: only after a staged write whose verdict is missing.
                    prop_assert_eq!(run.staged, 1);
                    prop_assert_eq!(w.mailbox.status().unwrap().state, JoinState::Joining);
                    prop_assert_eq!(&w.radio_cfg.0, &ssid.to_vec());
                    // The record is the old or the new one in full.
                    prop_assert!(w.record == record_before || record_is_new);
                    // The unit restarts: the sequence ends here.
                    break;
                }
            }
            prop_assert_eq!(w.gate.activity(), config::wifi::Activity::Idle);
        }
    }
}

// ---- the driver's own bounds, reached directly ----

/// A driver at the staging step, entered at `t`; returns it and the window's end.
fn at_staging(t: u64) -> (JoinDriver, u64) {
    let mut d = JoinDriver::new();
    d.start(t, false, false);
    d.address_cleared();
    d.config_set(t, true);
    d.connected(t);
    assert_eq!(
        d.address_found(t),
        JoinStep::Stage {
            lock_window_ms: JOIN_LOCK_WINDOW_MS
        }
    );
    (d, t + JOIN_LOCK_WINDOW_MS)
}

#[test]
fn staged_at_or_after_the_window_is_awaited_never_not_saved() {
    // I8: the write will end, so it is never reported as not saved and restored.
    for late in [0, 1, 10_000] {
        let (mut d, until) = at_staging(1_000);
        assert_eq!(
            d.deadline_ms(),
            None,
            "an attempt in flight has no deadline"
        );
        assert_eq!(d.tick(until + late), JoinStep::Wait);
        assert_eq!(
            d.stage_tried(until + late, StageTry::Staged),
            JoinStep::AwaitVerdict {
                timeout_ms: JOIN_VERDICT_TIMEOUT_MS
            }
        );
        assert_eq!(
            d.deadline_ms(),
            Some(until + late + JOIN_VERDICT_TIMEOUT_MS)
        );
    }
}

#[test]
fn only_the_retry_gap_has_a_deadline() {
    let (mut d, until) = at_staging(0);
    assert_eq!(d.stage_tried(10, StageTry::Busy), JoinStep::Wait);
    assert_eq!(
        d.deadline_ms(),
        Some(10 + config::wifi::JOIN_STAGE_RETRY_MS)
    );
    // A result in the gap belongs to no attempt: refused.
    assert_eq!(d.stage_tried(20, StageTry::Staged), JoinStep::Wait);
    assert_eq!(d.tick(109), JoinStep::Wait);
    assert_eq!(
        d.tick(110),
        JoinStep::Stage {
            lock_window_ms: until - 110
        }
    );
    // A busy that leaves no room for a retry is not saved.
    assert!(matches!(
        d.stage_tried(until - 50, StageTry::Busy),
        JoinStep::Finish(JoinEnd::Failed {
            reason: JoinReason::NotSaved,
            ..
        })
    ));
}

#[test]
fn ties_at_a_bound_reach_the_drivers_own_branches() {
    let failed = |reason, associated| {
        JoinStep::Finish(JoinEnd::Failed {
            reason,
            station_was_up: false,
            associated,
        })
    };
    // Connect: a success, or a failure, at exactly the bound is a timeout.
    let mut d = JoinDriver::new();
    d.start(0, false, false);
    d.config_set(0, true);
    assert_eq!(
        d.connected(JOIN_CONNECT_TIMEOUT_MS),
        failed(JoinReason::Failed, false)
    );
    let mut d = JoinDriver::new();
    d.start(0, false, false);
    d.config_set(0, true);
    assert_eq!(
        d.connect_failed(
            JOIN_CONNECT_TIMEOUT_MS,
            ConnectFailure::AuthenticationFailed
        ),
        failed(JoinReason::Failed, false)
    );
    // Address.
    let mut d = JoinDriver::new();
    d.start(0, false, false);
    d.address_cleared();
    d.config_set(0, true);
    d.connected(100);
    assert_eq!(
        d.address_found(100 + JOIN_ADDRESS_TIMEOUT_MS),
        failed(JoinReason::NoAddress, true)
    );
    // Verdict.
    let (mut d, _) = at_staging(0);
    d.stage_tried(5, StageTry::Staged);
    assert!(matches!(
        d.verdict(5 + JOIN_VERDICT_TIMEOUT_MS, true),
        JoinStep::Finish(JoinEnd::RestartUnknown(_))
    ));
    // Disconnect: the event at the bound moves on like the tick.
    let mut d = JoinDriver::new();
    d.start(0, false, true);
    d.address_cleared();
    assert_eq!(d.disconnected(JOIN_DISCONNECT_MS), JoinStep::SetCandidate);
}

#[test]
fn a_second_start_is_ignored_while_running() {
    let mut d = JoinDriver::new();
    assert_eq!(d.start(0, true, true), JoinStep::Wait);
    assert_eq!(d.start(10, false, false), JoinStep::Wait);
    assert_eq!(
        d.deadline_ms(),
        Some(JOIN_GRACE_MS),
        "the first join goes on"
    );
}

#[test]
fn finish_joined_hands_the_candidate_over_before_wiping() {
    let mut w = new_world();
    w.mailbox.publish_idle(true);
    w.mailbox
        .submit(false, b"Other", Some(b"otherpass".as_slice()))
        .unwrap();
    let cur = w.current.clone();
    w.mailbox
        .take_request(0, &mut w.gate, &cur.0, &cur.1)
        .unwrap();
    w.mailbox.finish_joined(&mut w.current.0, &mut w.current.1);
    assert_eq!(w.current.0.as_slice(), b"Other");
    assert_eq!(w.current.1.expose(), b"otherpass");
    assert!(w.mailbox.candidate().is_none());
}

/// Safety review of group 3, M1 (I7): the previous network's address still on the station at the
/// disconnect bound ends the join `Failed`, with nothing configured or stored.
#[test]
fn a_stale_address_at_the_disconnect_bound_fails_the_join() {
    let mut w = new_world();
    let s = Script {
        stale_address: true,
        ..Script::good()
    };
    let run = w
        .join(false, b"Other", Some(b"otherpass1"), &s)
        .expect("taken");
    expect_failed(&run, JoinReason::Failed, true);
    assert_eq!(run.ended_ms - run.started_ms, JOIN_DISCONNECT_MS);
    assert_eq!(run.radio_steps.len(), 1, "the disconnect only");
    assert!(run.stage_steps.is_empty());
    assert_eq!(w.record.0, b"Home".to_vec());
}

/// M1: an address that was never seen cleared is not taken (it may be the previous network's);
/// once the glue saw none, the next one is.
#[test]
fn an_address_is_taken_only_after_it_was_seen_cleared() {
    let mut d = JoinDriver::new();
    assert_eq!(d.start(0, false, false), JoinStep::SetCandidate);
    assert!(matches!(d.config_set(0, true), JoinStep::Connect { .. }));
    assert!(matches!(d.connected(500), JoinStep::AwaitAddress { .. }));
    assert_eq!(
        d.address_found(600),
        JoinStep::AwaitAddress {
            timeout_ms: JOIN_ADDRESS_TIMEOUT_MS - 100
        }
    );
    d.address_cleared();
    assert!(matches!(d.address_found(900), JoinStep::Stage { .. }));
    // Never seen cleared: no address is taken and the step ends `no_address` at its bound.
    let mut d = JoinDriver::new();
    d.start(0, false, false);
    d.config_set(0, true);
    d.connected(500);
    assert!(matches!(
        d.address_found(600),
        JoinStep::AwaitAddress { .. }
    ));
    assert!(matches!(
        d.tick(500 + JOIN_ADDRESS_TIMEOUT_MS),
        JoinStep::Finish(JoinEnd::Failed {
            reason: JoinReason::NoAddress,
            ..
        })
    ));
    // A report during the grace (still on the previous network) does not count.
    let mut d = JoinDriver::new();
    assert_eq!(d.start(0, true, true), JoinStep::Wait);
    d.address_cleared();
    assert_eq!(d.tick(JOIN_GRACE_MS), JoinStep::Disconnect);
    assert!(matches!(
        d.tick(JOIN_GRACE_MS + JOIN_DISCONNECT_MS),
        JoinStep::Finish(JoinEnd::Failed {
            reason: JoinReason::Failed,
            ..
        })
    ));
}
