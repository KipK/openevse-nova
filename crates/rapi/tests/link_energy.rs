//! Change `m2-phases-energy-meter`, task 3: the `$GU` read on request only (spec
//! `rapi-link`, "One energy read on request", design D8). L1.
mod link_support;

use link_support::{FakeController, Harness, Override};
use rapi::link::{EnergyReadError, Health, LinkConfig, Start, TargetKind};

const RUN_16: TargetKind = TargetKind::Run {
    current_a: 16,
    start: Start::Unlock,
};

fn gu_count(h: &Harness) -> usize {
    h.bodies().iter().filter(|b| **b == "GU").count()
}

fn synced() -> Harness {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    assert_eq!(h.link.health(), Health::Up);
    h
}

#[test]
fn scenario_no_periodic_read() {
    let mut h = synced();
    let from = h.sent.len();
    h.advance(600_000);
    assert_eq!(h.link.health(), Health::Up);
    assert!(
        !h.bodies_from(from).contains(&"GU"),
        "{:?}",
        h.bodies_from(from)
    );
    assert_eq!(gu_count(&h), 0);
    assert_eq!(h.link.take_energy_read(), None);
}

#[test]
fn scenario_read_while_synced() {
    let mut h = synced();
    h.ctl.override_next("GU", Override::Ok("1800 400000"));
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    assert_eq!(h.link.take_energy_read(), None, "pending");
    h.advance(100);
    assert_eq!(h.link.take_energy_read(), Some(Ok(400_000)));
    assert_eq!(h.link.take_energy_read(), None, "take once");
    assert_eq!(gu_count(&h), 1);
}

#[test]
fn scenario_read_while_the_link_is_down() {
    // Never started: the link is resyncing, not up.
    let mut h = Harness::new(LinkConfig::default(), FakeController::charging_v9());
    assert_eq!(
        h.link.request_energy_read(0),
        Err(EnergyReadError::LinkNotReady)
    );
    h.advance(100);
    assert_eq!(gu_count(&h), 0);

    // Down after a mute controller.
    let mut h = synced();
    h.ctl.mute = true;
    h.advance_until(30_000, |h| h.link.health() == Health::Down);
    let from = h.sent.len();
    assert_eq!(
        h.link.request_energy_read(h.now),
        Err(EnergyReadError::LinkNotReady)
    );
    h.advance(20_000);
    assert!(!h.bodies_from(from).contains(&"GU"));
    assert_eq!(h.link.take_energy_read(), None);
}

#[test]
fn scenario_control_command_overtakes_a_pending_read() {
    let mut h = synced();
    h.core = None;
    h.advance(100);
    let from = h.sent.len();
    h.core = Some(TargetKind::Run {
        current_a: 10,
        start: Start::Unlock,
    });
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.set_target(TargetKind::Run {
        current_a: 10,
        start: Start::Unlock,
    });
    h.advance(100);
    let bodies = h.bodies_from(from);
    let sc = bodies.iter().position(|b| *b == "SC 10 V").expect("SC");
    let gu = bodies.iter().position(|b| *b == "GU").expect("GU");
    assert!(sc < gu, "{bodies:?}");
    assert!(matches!(h.link.take_energy_read(), Some(Ok(_))));
}

#[test]
fn a_second_request_while_pending_is_busy() {
    let mut h = synced();
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    assert_eq!(
        h.link.request_energy_read(h.now),
        Err(EnergyReadError::Busy)
    );
    h.advance(100);
    // An untaken answer does not hold the slot.
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.advance(100);
    assert!(matches!(h.link.take_energy_read(), Some(Ok(_))));
}

#[test]
fn a_lost_reply_is_retried_once_then_fails() {
    let mut h = synced();
    h.ctl.override_next("GU", Override::Mute);
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.advance(10_000);
    assert_eq!(h.link.take_energy_read(), Some(Ok(12)), "the retry answers");
    assert_eq!(gu_count(&h), 2);

    h.ctl.override_next("GU", Override::Mute);
    h.ctl.override_next("GU", Override::Mute);
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.advance(10_000);
    assert_eq!(
        h.link.take_energy_read(),
        Some(Err(EnergyReadError::Failed))
    );
    assert_eq!(gu_count(&h), 4, "two tries per request");
}

#[test]
fn a_refused_read_fails_without_retry() {
    let mut h = synced();
    h.ctl.override_next("GU", Override::Nk(""));
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.advance(100);
    assert_eq!(
        h.link.take_energy_read(),
        Some(Err(EnergyReadError::Failed))
    );
    assert_eq!(gu_count(&h), 1);
}

#[test]
fn a_controller_reboot_fails_the_pending_read() {
    let mut h = synced();
    h.ctl.override_next("GU", Override::Mute);
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.advance(10);
    assert_eq!(h.link.take_energy_read(), None, "pending before the reboot");
    let ab = h.ctl.reboot(h.now, 0x01);
    h.receive(&ab);
    assert_eq!(
        h.link.take_energy_read(),
        Some(Err(EnergyReadError::Failed))
    );
}

#[test]
fn the_retry_goes_through_pick_after_control_and_polls() {
    let mut h = synced();
    h.core = None;
    h.advance(100);
    let from = h.sent.len();
    h.ctl.override_next("GU", Override::Mute);
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.advance(1);
    assert_eq!(h.bodies_from(from), ["GU"], "in flight");
    // A target change while the first `$GU` waits for its reply.
    let lower = TargetKind::Run {
        current_a: 10,
        start: Start::Unlock,
    };
    h.core = Some(lower);
    h.set_target(lower);
    h.advance(10_000);
    let bodies = h.bodies_from(from);
    let gu: Vec<usize> = (0..bodies.len()).filter(|i| bodies[*i] == "GU").collect();
    assert_eq!(gu.len(), 2, "{bodies:?}");
    let sc = bodies.iter().position(|b| *b == "SC 10 V").expect("SC");
    assert!(gu[0] < sc && sc < gu[1], "GU, SC, GU: {bodies:?}");
    assert_eq!(h.link.take_energy_read(), Some(Ok(12)));
}

#[test]
fn the_two_tries_are_never_back_to_back() {
    let mut h = synced();
    // `$GG` is due again within the first reply timeout.
    h.ctl.override_next("GU", Override::Mute);
    let from = h.sent.len();
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.advance(10_000);
    let bodies = h.bodies_from(from);
    let gu: Vec<usize> = (0..bodies.len()).filter(|i| bodies[*i] == "GU").collect();
    assert_eq!(gu.len(), 2, "{bodies:?}");
    assert!(
        bodies[gu[0] + 1..gu[1]].contains(&"GG"),
        "a poll between the tries: {bodies:?}"
    );
}

#[test]
fn a_link_going_down_during_the_read_fails_it() {
    let mut h = synced();
    h.ctl.override_next("GU", Override::Mute);
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.advance(1);
    h.ctl.mute = true;
    h.advance_until(30_000, |h| h.link.health() == Health::Down);
    assert_eq!(
        h.link.take_energy_read(),
        Some(Err(EnergyReadError::Failed))
    );
}

/// Reads the `$GU` total, then asks for the status reading the import waits for (D7), at
/// the answer's time; returns that time.
fn read_then_ask_status(h: &mut Harness) -> u64 {
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    h.advance_until(5000, |h| gu_count(h) > 0);
    assert!(matches!(h.link.take_energy_read(), Some(Ok(_))));
    let answered_at = h.now;
    h.link.request_status_soon(answered_at);
    answered_at
}

fn gs_sent_after(h: &Harness, from: usize) -> Vec<u64> {
    h.sent[from..]
        .iter()
        .filter(|s| s.body == "GS")
        .map(|s| s.at_ms)
        .collect()
}

#[test]
fn a_status_reading_follows_the_answer_before_the_next_poll() {
    let mut h = synced();
    let last_gs = h
        .sent
        .iter()
        .rev()
        .find(|s| s.body == "GS")
        .map(|s| s.at_ms)
        .expect("resync GS");
    let answered_at = read_then_ask_status(&mut h);
    let from = h.sent.len();
    h.advance(100);
    let polled_at = last_gs + u64::from(h.link.config().polls.status_ms);
    assert!(polled_at > h.now, "no regular poll due in the window");
    assert_eq!(
        gs_sent_after(&h, from).len(),
        1,
        "{:?}",
        h.bodies_from(from)
    );
    let state = h.link.snapshot().state.expect("state");
    assert!(state.observed_at_ms > answered_at, "{state:?}");
    // Coalesced: the regular poll is counted from this reading, not sent on top of it.
    let from = h.sent.len();
    h.advance(4800);
    assert!(
        gs_sent_after(&h, from).is_empty(),
        "{:?}",
        h.bodies_from(from)
    );
}

#[test]
fn a_control_frame_goes_before_the_status_reading() {
    for (target, control) in [
        (
            TargetKind::Run {
                current_a: 10,
                start: Start::Unlock,
            },
            "SC 10 V",
        ),
        (TargetKind::Pause, "FS"),
    ] {
        let mut h = synced();
        read_then_ask_status(&mut h);
        // Both wait for the same pick: the control frame goes first.
        let from = h.sent.len();
        assert!(h.link.next_deadline_ms() <= Some(h.now), "the GS is ready");
        h.core = Some(target);
        h.set_target(target);
        h.advance(100);
        let bodies = h.bodies_from(from);
        let ctl = bodies.iter().position(|b| *b == control).expect(control);
        let gs = bodies.iter().position(|b| *b == "GS").expect("GS");
        assert!(ctl < gs, "{bodies:?}");
    }
}

#[test]
fn the_status_reading_is_not_sent_while_not_synced() {
    let mut h = synced();
    h.ctl.mute = true;
    h.advance_until(30_000, |h| h.link.health() == Health::Down);
    let from = h.sent.len();
    h.link.request_status_soon(h.now);
    h.advance(20_000);
    let bodies = h.bodies_from(from);
    assert!(
        !bodies.is_empty() && bodies.iter().all(|b| *b == "GV"),
        "{bodies:?}"
    );
}

#[test]
fn a_later_reading_makes_the_status_reading_needless() {
    // An `$AT` observed after the request: nothing more to read.
    let mut h = synced();
    read_then_ask_status(&mut h);
    h.now += 1;
    let at = h.ctl.at_line();
    h.receive(&at);
    let from = h.sent.len();
    h.advance(100);
    assert!(
        gs_sent_after(&h, from).is_empty(),
        "{:?}",
        h.bodies_from(from)
    );

    // One observed in the same millisecond may predate the answer: the `$GS` still goes.
    let mut h = synced();
    read_then_ask_status(&mut h);
    let at = h.ctl.at_line();
    h.receive(&at);
    let from = h.sent.len();
    h.advance(100);
    assert_eq!(
        gs_sent_after(&h, from).len(),
        1,
        "{:?}",
        h.bodies_from(from)
    );

    // Any `$GS` sent after the request answers it: one frame for both requests.
    let mut h = synced();
    read_then_ask_status(&mut h);
    h.link.request_status_now(h.now);
    let from = h.sent.len();
    h.advance(100);
    assert_eq!(
        gs_sent_after(&h, from).len(),
        1,
        "{:?}",
        h.bodies_from(from)
    );
}
