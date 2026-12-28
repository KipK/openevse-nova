//! Change `m1-debug-console`, tasks 2.1–2.3: the console exchange on the link, its guards
//! at submit and at the pick, and what Nova does after a console set (design D5, D6). Every
//! frame is checked by the harness: the link's own against the `rapi-link` invariants, the
//! console's against the allowed commands and their guards. L1.
mod link_support;

use link_support::{line, parse_frame, FakeController, Harness, Override};
use rapi::link::{
    ConsoleEffect, ConsoleLimits, ConsoleOutcome, ConsoleRefused, ConsoleRequest, ConsoleResult,
    Health, LinkConfig, PollPeriods, Start, TargetKind, CONSOLE_RESTART_WAIT_MS,
};
use rapi::ConsoleCommand;

const RUN_16: TargetKind = TargetKind::Run {
    current_a: 16,
    start: Start::Unlock,
};

/// Guard inputs of a commissioned unit: installer maximum 32 A, effective cap 16 A, no
/// reset, no off window.
const LIMITS: ConsoleLimits = ConsoleLimits {
    ceiling_ma: 32_000,
    permitted_ma: 16_000,
    reset_latch: false,
    enable_not_before_ms: 0,
    update_hold: false,
    rfid_closed: false,
    installer_max_ma: 32_000,
};

fn cmd(text: &str) -> ConsoleCommand {
    ConsoleCommand::parse(text.as_bytes()).expect("an allowed command")
}

fn refused(reason: ConsoleRefused) -> ConsoleResult {
    ConsoleResult::Refused(reason)
}

fn ok(text: &str) -> ConsoleResult {
    ConsoleResult::Ok(heapless::String::try_from(text).unwrap())
}

/// Charging at 16 A, synced and settled, console limits handed in.
fn charging() -> Harness {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.set_console_limits(LIMITS);
    h.advance(100);
    h
}

/// Idle (state A), run target 16 A that may release the boot lock.
fn idle() -> Harness {
    let mut h = Harness::started(FakeController::idle_v9(), Some(RUN_16));
    h.set_console_limits(LIMITS);
    h.advance(100);
    h
}

/// Nova applied 16 A, then paused: the controller sleeps by Nova's `$FS`.
fn paused() -> Harness {
    let mut h = charging();
    h.core = Some(TargetKind::Pause);
    h.advance(2000);
    assert_eq!(h.ctl.state, 0xFE, "{:?}", h.bodies());
    h
}

/// The refusal of a submit that ended at once.
fn refusal(r: Result<u32, ConsoleOutcome>) -> ConsoleResult {
    r.expect_err("ended at submit").result
}

fn outcome(h: &Harness, id: u32) -> ConsoleOutcome {
    h.console_outcome(id).cloned().expect("an outcome")
}

/// Takes the next frame without delivering its answer; the caller delivers the chunks.
fn take_frame(h: &mut Harness) -> Vec<Vec<u8>> {
    h.send_one().expect("a frame")
}

fn deliver(h: &mut Harness, chunks: Vec<Vec<u8>>) {
    for chunk in chunks {
        h.receive(&chunk);
    }
}

/// A link frame is in flight with its answer held back (the caller delivers it).
fn link_frame_in_flight(h: &mut Harness) -> Vec<Vec<u8>> {
    h.link.request_status_now(h.now);
    let chunks = take_frame(h);
    assert_eq!(h.sent.last().unwrap().body, "GS");
    chunks
}

// ---- 2.1 exchange ---------------------------------------------------------------------

#[test]
fn scenario_read_answered() {
    let mut h = charging();
    let snapshot = h.link.snapshot().clone();
    let target = h.link.target_in_force();
    let events = h.events.len();
    let sent = h.sent.len();
    let id = h.console("$GE").expect("accepted");
    assert_eq!(h.console_bodies(), ["GE"]);
    assert_eq!(h.console_sent[0].id, id);
    assert_eq!(outcome(&h, id).result, ok("16 0000"));
    assert_eq!(outcome(&h, id).effect, ConsoleEffect::None);
    // The console exchange is invisible to the link's bookkeeping.
    assert_eq!(h.link.snapshot(), &snapshot);
    assert_eq!(h.link.target_in_force(), target);
    assert_eq!(h.events.len(), events, "{:?}", &h.events[events..]);
    assert_eq!(h.sent.len(), sent, "no link frame at the same time");
}

#[test]
fn scenario_link_down() {
    let mut h = charging();
    h.ctl.mute = true;
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    let from = h.sent.len();
    assert_eq!(
        refusal(h.console("$GV")),
        refused(ConsoleRefused::LinkNotReady)
    );
    h.advance(12_000);
    assert!(h.console_sent.is_empty());
    assert!(h.bodies_from(from).iter().all(|b| *b == "GV"));
    assert!(h.bodies_from(from).len() >= 2, "probes went on");
}

#[test]
fn scenario_controller_reboots_during_a_console_read() {
    // In flight: the console `$GE` is on the wire when `$AB` arrives.
    let mut h = charging();
    let id = h.console_only(cmd("$GE")).unwrap();
    let _lost = take_frame(&mut h);
    assert_eq!(h.console_bodies(), ["GE"]);
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    assert_eq!(outcome(&h, id).result, ConsoleResult::LinkLost);
    assert_eq!(h.bodies_from(from)[..2], ["SC 16 V", "GV"]);
    h.advance(5000);
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.console_sent.len(), 1, "never re-sent");

    // Not sent yet: `$AB` before the link had a free slot.
    let mut h = charging();
    let held = link_frame_in_flight(&mut h);
    let id = h.console_only(cmd("$GE")).unwrap();
    drop(held);
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    assert_eq!(outcome(&h, id).result, ConsoleResult::LinkLost);
    assert_eq!(h.bodies_from(from)[..2], ["SC 16 V", "GV"]);
    h.advance(5000);
    assert!(h.console_sent.is_empty());
}

/// Never picked at or after `send_by_ms`: a request whose deadline is the very end of the
/// console gap expires; one ms later it is sent at the end of the gap.
#[test]
fn console_command_expires_at_its_send_deadline() {
    for (margin_ms, sent) in [(0, false), (1, true)] {
        let mut h = charging();
        h.console("$GE").unwrap();
        let ended = h.now;
        h.advance(1);
        let request = ConsoleRequest {
            id: 99,
            command: cmd("$GV"),
            send_by_ms: ended + 1000 + margin_ms,
        };
        h.link.submit_console(h.now, request).expect("accepted");
        h.advance(3000);
        let o = outcome(&h, 99);
        assert_eq!(
            h.console_sent.len(),
            1 + usize::from(sent),
            "margin {margin_ms}"
        );
        if sent {
            assert_eq!(h.console_sent[1].at_ms, ended + 1000);
            assert!(matches!(o.result, ConsoleResult::Ok(_)));
        } else {
            assert_eq!(o.result, ConsoleResult::Expired);
        }
    }
}

/// The firmware's check before the UART write: a frame picked before its deadline but not
/// written ends `expired`, its sequence id is reused, and it does not count as sent for the
/// run-state spacing.
#[test]
fn console_frame_not_written_ends_expired() {
    let mut h = charging();
    let id = h.console_only(cmd("$FS")).unwrap();
    // The state read at the pick first.
    let read = take_frame(&mut h);
    assert_eq!(h.sent.last().unwrap().body, "GS");
    deliver(&mut h, read);
    let frame = h.link.poll_transmit(h.now).expect("the console frame");
    let (body, seq) = parse_frame(frame.as_bytes());
    assert_eq!(body, "FS");
    let send_by = h.link.console_send_by().expect("a console frame");
    h.now = send_by;
    h.link.console_not_sent(h.now);
    assert_eq!(h.link.console_send_by(), None);
    let from = h.sent.len();
    h.pump();
    assert_eq!(outcome(&h, id).result, ConsoleResult::Expired);
    assert_eq!(outcome(&h, id).effect, ConsoleEffect::None);
    assert_eq!(h.ctl.state, 0x03, "never written");
    assert_eq!(h.sent[from].seq, seq, "sequence id unused, so reused");
    // Not sent, so no 60 s spacing from it.
    h.advance(1000);
    let id = h.console("$FS").expect("accepted");
    assert_eq!(h.console_bodies(), ["FS"]);
    assert!(matches!(outcome(&h, id).result, ConsoleResult::Ok(_)));
    // A frame of the link's own is not affected.
    h.link.request_status_now(h.now);
    let _ = take_frame(&mut h);
    h.link.console_not_sent(h.now);
    assert!(h.link.in_flight_sent_at_ms().is_some());
}

#[test]
fn console_current_reply_ignored_after_a_newer_capacity_reading() {
    let mut h = charging();
    let id = h.console_only(cmd("$SC 24 V")).unwrap();
    let reply = take_frame(&mut h);
    assert_eq!(h.ctl.capacity_a, 24);
    // An `$AT` that left the controller before it ran the console `$SC` (v9 sends its own
    // after the reply): newer than the frame for the link, older than its effect.
    h.receive(&line("AT 03 03 16 0040"));
    let from = h.sent.len();
    deliver(&mut h, reply);
    assert_eq!(h.link.snapshot().capacity_a.unwrap().value, 16);
    h.pump();
    assert_eq!(outcome(&h, id).result, ok("24"));
    h.advance(1000);
    // Neither value is trusted: Nova's current counts as not applied, so its `$SC` goes
    // out again, and the capacity is read again at once.
    assert_eq!(h.bodies_from(from)[..2], ["SC 16 V", "GC"]);
    assert_eq!(h.ctl.capacity_a, 16);
}

#[test]
fn console_current_reply_value_is_used_not_the_typed_one() {
    let mut h = charging();
    // The controller clamps the console's 24 A to 16 A.
    h.ctl.override_next("SC", Override::Ok("16"));
    let from = h.sent.len();
    let id = h.console("$SC 24 V").unwrap();
    assert_eq!(outcome(&h, id).result, ok("16"));
    assert_eq!(h.link.snapshot().capacity_a.unwrap().value, 16);
    h.advance(2000);
    assert!(
        !h.bodies_from(from).contains(&"SC 16 V"),
        "corrected from the typed value: {:?}",
        h.bodies_from(from)
    );
    // Without a value the capacity is read at once.
    h.ctl.override_next("SC", Override::Nk(""));
    h.advance(1000);
    let from = h.sent.len();
    let id = h.console("$SC 20 V").unwrap();
    assert_eq!(
        outcome(&h, id).result,
        ConsoleResult::Nk(Default::default())
    );
    assert_eq!(h.bodies_from(from)[..2], ["SC 16 V", "GC"]);
}

#[test]
fn console_exchanges_keep_their_gap() {
    let mut h = charging();
    let first = h.console("$GE").unwrap();
    let ended = h.now;
    assert!(h.console_outcome(first).is_some());
    let second = h.console("$GV").unwrap();
    h.advance(999);
    assert_eq!(h.console_sent.len(), 1, "within the gap");
    assert!(h.console_outcome(second).is_none());
    h.advance(1);
    assert_eq!(h.console_sent.len(), 2);
    assert_eq!(h.console_sent[1].at_ms, ended + 1000);
}

#[test]
fn malformed_console_reply_leaves_the_snapshot_unchanged() {
    let mut h = charging();
    let snapshot = h.link.snapshot().clone();
    let counters = h.link.counters();
    h.ctl.override_next("GS", Override::Ok("zz"));
    let id = h.console("$GS").unwrap();
    assert_eq!(outcome(&h, id).result, ok("zz"));
    h.ctl.override_next("GE", Override::Ok("6 ffff"));
    let id = h.console("$GE");
    // Within the gap: pending until the next second.
    h.advance(1000);
    assert_eq!(outcome(&h, id.unwrap()).result, ok("6 ffff"));
    let after = h.link.snapshot();
    assert_eq!(after.state, snapshot.state);
    assert_eq!(after.settings, snapshot.settings);
    assert_eq!(after.capacity_a.unwrap().value, 16);
    assert_eq!(h.link.counters().bad_payloads, counters.bad_payloads);
}

// ---- 2.2 guards -------------------------------------------------------------------------

#[test]
fn scenario_charge_starts_while_a_restart_waits() {
    let mut h = idle();
    let held = link_frame_in_flight(&mut h);
    let id = h.console_only(cmd("$FR")).expect("accepted while idle");
    deliver(&mut h, held);
    // The vehicle starts charging before the link has a free slot for the `$FR`.
    h.ctl.state = 0x03;
    let at = h.ctl.at_line();
    h.inject(&at);
    assert_eq!(outcome(&h, id).result, refused(ConsoleRefused::Charging));
    assert!(h.console_sent.is_empty());
    assert!(h.ctl.restarts_requested.is_empty());
}

#[test]
fn scenario_stale_target() {
    let mut h = charging();
    h.core = None;
    h.advance(10_500);
    assert_eq!(
        refusal(h.console("$SC 32 V")),
        refused(ConsoleRefused::Stale)
    );
    for set in ["$FS", "$FE", "$FD", "$FR"] {
        assert_eq!(refusal(h.console(set)), refused(ConsoleRefused::Stale));
    }
    // Reads stay allowed.
    assert!(h.console("$GE").is_ok());
    assert_eq!(h.console_bodies(), ["GE"]);

    // Fresh at submit, stale when the link picks it.
    let mut h = charging();
    h.core = None;
    h.advance(9_000);
    let id = h.console_only(cmd("$SC 32 V")).expect("fresh at submit");
    // The link is busy until the target is stale.
    let held = link_frame_in_flight(&mut h);
    h.now += 1_500;
    deliver(&mut h, held);
    h.pump();
    assert_eq!(outcome(&h, id).result, refused(ConsoleRefused::Stale));
    assert!(h.console_sent.is_empty());
}

#[test]
fn scenario_current_above_the_installer_maximum() {
    let mut h = charging();
    h.set_console_limits(ConsoleLimits {
        ceiling_ma: 16_000,
        ..LIMITS
    });
    assert_eq!(
        refusal(h.console("$SC 32 V")),
        refused(ConsoleRefused::AboveInstallerMax)
    );
    assert_eq!(
        refusal(h.console("$SC 17 V")),
        refused(ConsoleRefused::AboveInstallerMax)
    );
    assert!(h.console_sent.is_empty());
    // Amps rounded down: 16.9 A allows 16 A, not 17 A.
    h.set_console_limits(ConsoleLimits {
        ceiling_ma: 16_900,
        ..LIMITS
    });
    assert_eq!(
        refusal(h.console("$SC 17 V")),
        refused(ConsoleRefused::AboveInstallerMax)
    );
    assert!(h.console("$SC 16 V").is_ok());

    // Lowered between submit and pick.
    let mut h = charging();
    let held = link_frame_in_flight(&mut h);
    let id = h.console_only(cmd("$SC 20 V")).unwrap();
    h.set_console_limits(ConsoleLimits {
        ceiling_ma: 16_000,
        ..LIMITS
    });
    deliver(&mut h, held);
    h.pump();
    assert_eq!(
        outcome(&h, id).result,
        refused(ConsoleRefused::AboveInstallerMax)
    );
    assert!(h.console_sent.is_empty());
}

#[test]
fn scenario_unit_not_commissioned() {
    let mut h = paused();
    h.set_console_limits(ConsoleLimits {
        ceiling_ma: 0,
        permitted_ma: 0,
        ..LIMITS
    });
    h.advance(60_000);
    for text in ["$FE", "$SC 6 V"] {
        assert_eq!(
            refusal(h.console(text)),
            refused(ConsoleRefused::AboveInstallerMax),
            "{text}"
        );
    }
    assert!(h.console_sent.is_empty());
}

#[test]
fn scenario_relay_cycling_from_the_console() {
    let mut h = paused();
    h.advance(60_000);
    let id = h.console("$FE").expect("accepted");
    h.advance(100);
    assert!(matches!(outcome(&h, id).result, ConsoleResult::Ok(_)));
    let fe_at = h.console_sent.last().unwrap().at_ms;
    h.advance(fe_at + 10_000 - h.now);
    assert_eq!(
        refusal(h.console("$FS")),
        refused(ConsoleRefused::TooSoon { retry_after_s: 50 })
    );
    h.advance(49_000);
    assert_eq!(
        refusal(h.console("$FD")),
        refused(ConsoleRefused::TooSoon { retry_after_s: 1 })
    );
    let run_state_frames = h
        .console_sent
        .iter()
        .filter(|c| c.at_ms < fe_at + 60_000 && matches!(c.body.as_str(), "FS" | "FE" | "FD"))
        .count();
    assert_eq!(run_state_frames, 1);
    h.advance(1000);
    assert!(h.console("$FS").is_ok(), "60 s after the send");
}

#[test]
fn scenario_minimum_off_time_kept() {
    let mut h = paused();
    h.advance(60_000);
    h.set_console_limits(ConsoleLimits {
        enable_not_before_ms: h.now + 50_000,
        ..LIMITS
    });
    assert_eq!(
        refusal(h.console("$FE")),
        refused(ConsoleRefused::TooSoon { retry_after_s: 50 })
    );
    assert!(h.console_sent.is_empty());

    // The window restarts between submit and pick.
    let mut h = paused();
    h.advance(60_000);
    let held = link_frame_in_flight(&mut h);
    let id = h.console_only(cmd("$FE")).expect("outside the window");
    h.set_console_limits(ConsoleLimits {
        enable_not_before_ms: h.now + 60_000,
        ..LIMITS
    });
    deliver(&mut h, held);
    h.pump();
    assert_eq!(
        outcome(&h, id).result,
        refused(ConsoleRefused::TooSoon { retry_after_s: 60 })
    );
    assert!(h.console_sent.is_empty());
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn scenario_fault_not_cleared_from_the_console() {
    let mut h = charging();
    let at = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&at);
    for text in ["$FS", "$FD", "$FE", "$FR"] {
        assert_eq!(
            refusal(h.console(text)),
            refused(ConsoleRefused::Fault),
            "{text}"
        );
    }
    assert!(h.console_sent.is_empty());
    assert_eq!(h.ctl.state, 0x06);

    // The fault arrives between submit and pick.
    let mut h = charging();
    let held = link_frame_in_flight(&mut h);
    let id = h.console_only(cmd("$FS")).unwrap();
    deliver(&mut h, held);
    let at = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&at);
    assert_eq!(outcome(&h, id).result, refused(ConsoleRefused::Fault));
    assert!(h.console_sent.is_empty());
}

/// Nova applied `applied_a`, the user paused, a console `$SC console_a V` may follow, then a
/// cap goes to `permitted_ma` (handed in, as the charger does on every turn); 60 s later a
/// console `$FE`. Returns the `$SC` result, the `$FE` result and the controller's current
/// once the `$FE` closed the relay (or not).
fn resume_under_a_pause(
    applied_a: u8,
    console_a: Option<u8>,
    permitted_ma: u32,
) -> (Option<ConsoleResult>, ConsoleResult, u8) {
    let mut ctl = FakeController::charging_v9();
    ctl.eeprom_max_a = 40;
    let target = TargetKind::Run {
        current_a: applied_a,
        start: Start::Unlock,
    };
    let mut h = Harness::started(ctl, Some(target));
    h.set_console_limits(ConsoleLimits {
        ceiling_ma: 32_000,
        permitted_ma: u32::from(applied_a) * 1000,
        ..LIMITS
    });
    h.advance(100);
    assert_eq!(h.ctl.capacity_a, applied_a);
    h.core = Some(TargetKind::Pause);
    h.advance(2000);
    let set = console_a.map(|a| match h.console(&format!("$SC {a} V")) {
        Ok(id) => {
            h.advance_until(5000, |h| h.console_outcome(id).is_some());
            let o = outcome(&h, id);
            assert_eq!(o.effect, ConsoleEffect::Kept, "no current under a pause");
            o.result
        }
        Err(o) => o.result,
    });
    h.set_console_limits(ConsoleLimits {
        permitted_ma,
        ..h.console_limits
    });
    h.advance(60_000);
    let result = match h.console("$FE") {
        Ok(id) => {
            h.advance(100);
            outcome(&h, id).result
        }
        Err(o) => o.result,
    };
    if result == refused(ConsoleRefused::CapacityMismatch) {
        assert!(!h.console_bodies().contains(&"FE"));
    }
    // Past the 0x00 phase of the `$FE`: the relay closed, if it does.
    h.advance(300);
    (set, result, h.ctl.capacity_a)
}

/// Round 5 decision 2: under a pause a console `$SC` above the current Nova applied is
/// refused, so the `$FE` closes the relay at Nova's 16 A.
#[test]
fn scenario_raised_current_then_resume_under_a_pause() {
    let (set, result, capacity_a) = resume_under_a_pause(16, Some(32), 16_000);
    assert_eq!(set, Some(refused(ConsoleRefused::AboveInstallerMax)));
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
    assert_eq!(capacity_a, 16);
    // A lower one is written (on a confirmed sleep) and kept.
    let (set, result, capacity_a) = resume_under_a_pause(16, Some(10), 16_000);
    assert!(matches!(set, Some(ConsoleResult::Ok(_))), "{set:?}");
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
    assert_eq!(capacity_a, 10);
}

/// Round 5 decision 1: Nova applies the lowered cap during the pause, so the `$FE` closes the
/// relay at it.
#[test]
fn scenario_installer_maximum_lowered_during_a_pause() {
    // The charger's effective cap follows the installer maximum (min of every cap).
    let (_, result, capacity_a) = resume_under_a_pause(32, None, 16_000);
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
    assert_eq!(capacity_a, 16);
}

#[test]
fn scenario_other_cap_lowered_during_a_pause() {
    let (_, result, capacity_a) = resume_under_a_pause(32, None, 10_000);
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
    assert_eq!(capacity_a, 10);
}

/// Units (safety pass f741e9e): whole amps against mA, the cap never rounded up.
#[test]
fn capacity_check_compares_amps_against_milliamps() {
    let (_, result, capacity_a) = resume_under_a_pause(16, None, 15_500);
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
    assert_eq!(capacity_a, 15);
    let (_, _, capacity_a) = resume_under_a_pause(16, None, 16_000);
    assert_eq!(capacity_a, 16);
    // The console bound too: 16 A against a 15.5 A cap.
    let (set, _, _) = resume_under_a_pause(16, Some(16), 15_500);
    assert!(
        matches!(set, Some(ConsoleResult::Ok(_))),
        "before the cap: {set:?}"
    );
}

/// Spec "Console current above Nova's under a pause" (round 5 decision 2): under a pause a
/// console `$SC` is bounded by the current Nova applied and by the effective cap in force.
#[test]
fn scenario_console_current_above_novas_under_a_pause() {
    let mut h = paused();
    h.advance(1000);
    for text in ["$SC 17 V", "$SC 24 V"] {
        assert_eq!(
            refusal(h.console(text)),
            refused(ConsoleRefused::AboveInstallerMax),
            "{text}"
        );
    }
    // A cap above Nova's 16 A does not lift Nova's bound.
    h.set_console_limits(ConsoleLimits {
        permitted_ma: 32_000,
        ..LIMITS
    });
    assert_eq!(
        refusal(h.console("$SC 24 V")),
        refused(ConsoleRefused::AboveInstallerMax)
    );
    // The cap drops while a link frame is in flight: refused at once, before Nova lowers.
    let held = link_frame_in_flight(&mut h);
    h.set_console_limits(ConsoleLimits {
        permitted_ma: 12_000,
        ..LIMITS
    });
    assert_eq!(h.ctl.capacity_a, 16, "not lowered yet");
    assert_eq!(
        refusal(h.console_only(cmd("$SC 16 V"))),
        refused(ConsoleRefused::AboveInstallerMax)
    );
    deliver(&mut h, held);
    h.pump();
    // The cap drops to 10 A: Nova lowers the controller to it, and 16 A is now refused.
    h.set_console_limits(ConsoleLimits {
        permitted_ma: 10_000,
        ..LIMITS
    });
    h.advance(2000);
    assert_eq!(h.ctl.capacity_a, 10);
    assert_eq!(
        refusal(h.console("$SC 16 V")),
        refused(ConsoleRefused::AboveInstallerMax)
    );
    assert!(h.console_sent.is_empty());
    let id = h.console("$SC 8 V").expect("within both");
    h.advance_until(3000, |h| h.console_outcome(id).is_some());
    assert!(matches!(outcome(&h, id).result, ConsoleResult::Ok(_)));
    assert_eq!(h.ctl.capacity_a, 8);
}

/// Spec "Cap lowered during a pause is applied" (`m1-rapi-link-and-constraints` D3): no
/// console involved. Nova lowers a paused controller to a lowered cap (6 A at least), and
/// never raises it under the pause.
#[test]
fn scenario_cap_lowered_during_a_pause_is_applied() {
    let mut h = paused();
    h.advance(1000);
    assert_eq!(h.ctl.capacity_a, 16);
    // A `$GG` poll holds the line past a pulse's due time; the cap drops meanwhile.
    let exchange_ms = u64::from(h.link.config().reply_timeout_ms);
    let pulse_ms = u64::from(h.link.config().heartbeat_interval_s) * 1000 / 3;
    let last_pulse = h
        .sent
        .iter()
        .rev()
        .find(|s| s.body == "SY")
        .expect("pulsing");
    let pulse_due = last_pulse.at_ms + pulse_ms;
    h.advance((pulse_due - 1200).saturating_sub(h.now));
    h.ctl.override_next("GG", Override::Mute);
    let from = h.sent.len();
    h.advance_until(1500, |h| h.sent[from..].iter().any(|s| s.body == "GG"));
    let gg = h.sent.len() - 1;
    assert_eq!(h.sent[gg].body, "GG");
    assert!(
        h.sent[gg].at_ms + exchange_ms > pulse_due,
        "a pulse falls due meanwhile"
    );
    h.set_console_limits(ConsoleLimits {
        permitted_ma: 10_000,
        ..LIMITS
    });
    h.advance(exchange_ms + 100);
    let bodies = h.bodies_from(gg + 1);
    assert_eq!(
        bodies.first(),
        Some(&"SC 10 V"),
        "ahead of polls and the pulse"
    );
    assert!(bodies.contains(&"SY"), "{bodies:?}");
    assert_eq!(h.ctl.capacity_a, 10);
    // Below the minimum: the minimum.
    h.set_console_limits(ConsoleLimits {
        permitted_ma: 0,
        ..LIMITS
    });
    h.pump();
    assert_eq!(h.ctl.capacity_a, 6);
    // Raised again: nothing under the pause.
    let from = h.sent.len();
    h.set_console_limits(LIMITS);
    h.advance(10_000);
    assert!(
        !h.bodies_from(from).iter().any(|b| b.starts_with("SC ")),
        "{:?}",
        h.bodies_from(from)
    );
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0xFE, 6));
}

/// A capacity reading older than 5 s is refreshed with `$GC` before the `$FE` is judged.
#[test]
fn stale_capacity_is_read_again_before_a_console_resume() {
    for raised_silently in [false, true] {
        let mut h = paused();
        // A cap above Nova's 16 A: a raise within it is the controller's own, not lowered.
        h.set_console_limits(ConsoleLimits {
            permitted_ma: 32_000,
            ..LIMITS
        });
        h.advance(60_000);
        let age = h.now - h.link.snapshot().capacity_a.unwrap().observed_at_ms;
        assert!(age > 5000, "idle `$GC` poll: the reading is {age} ms old");
        if raised_silently {
            // Changed without an `$AT` (e.g. under the controller's own suppression).
            h.ctl.capacity_a = 20;
        }
        let from = h.sent.len();
        let id = h.console_only(cmd("$FE")).expect("judged at the pick");
        h.pump();
        h.advance(100);
        // The state read of the pick, then the capacity read of the `$FE` guard.
        assert_eq!(h.bodies_from(from)[..2], ["GS", "GC"]);
        let result = outcome(&h, id).result;
        if raised_silently {
            assert_eq!(result, refused(ConsoleRefused::CapacityMismatch));
            assert!(h.console_sent.is_empty());
        } else {
            assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
            assert_eq!(h.console_bodies(), ["FE"]);
        }
    }
}

#[test]
fn scenario_disable_refused_while_charging() {
    let mut h = charging();
    assert_eq!(refusal(h.console("$FD")), refused(ConsoleRefused::Charging));
    // The relay flag alone (state B with the relay closed).
    let mut h = idle();
    h.inject(&line("AT 02 02 16 0040"));
    assert_eq!(refusal(h.console("$FD")), refused(ConsoleRefused::Charging));
    // State D is a fault state as well: refused for it first.
    let mut h = idle();
    h.inject(&line("AT 04 02 16 0000"));
    assert_eq!(refusal(h.console("$FD")), refused(ConsoleRefused::Fault));
    assert!(h.console_sent.is_empty());
}

/// A state reading older than `status_ms + reply_timeout_ms` is refreshed with `$GS`
/// before `$FD`/`$FR` is judged.
#[test]
fn stale_state_is_read_again_before_a_console_restart() {
    let cfg = LinkConfig {
        polls: PollPeriods {
            status_ms: 60_000,
            ..PollPeriods::default()
        },
        ..LinkConfig::default()
    };
    for charging_silently in [false, true] {
        let mut h = Harness::new(cfg, FakeController::idle_v9());
        h.core = Some(RUN_16);
        h.start();
        h.set_console_limits(LIMITS);
        // The 60 s `$GS` poll gets no answer: the resync reading is 62 s old when it
        // times out, and the retry waits 1 s.
        h.ctl.override_next("GS", Override::Mute);
        h.advance(62_100);
        let age = h.now - h.link.snapshot().state.unwrap().observed_at_ms;
        assert!(age >= 62_000, "{age}");
        if charging_silently {
            h.ctl.state = 0x03;
        }
        let from = h.sent.len();
        let id = h.console_only(cmd("$FR")).expect("judged at the pick");
        h.pump();
        h.advance(2000);
        let gs = h.sent[from..]
            .iter()
            .find(|s| s.body == "GS")
            .expect("state read again");
        if charging_silently {
            assert_eq!(outcome(&h, id).result, refused(ConsoleRefused::Charging));
            assert!(h.ctl.restarts_requested.is_empty());
        } else {
            assert_eq!(h.console_bodies(), ["FR"]);
            assert!(gs.at_ms <= h.console_sent[0].at_ms);
        }
    }
}

#[test]
fn scenario_set_during_a_factory_reset() {
    let mut h = paused();
    h.advance(60_000);
    h.set_console_limits(ConsoleLimits {
        reset_latch: true,
        ..LIMITS
    });
    for set in ["$FE", "$FS", "$SC 10 V", "$FD", "$FR"] {
        assert_eq!(
            refusal(h.console(set)),
            refused(ConsoleRefused::Busy),
            "{set}"
        );
    }
    assert!(h.console("$GE").is_ok(), "reads stay allowed");
    assert_eq!(h.console_bodies(), ["GE"]);

    // The latch is taken between submit and pick.
    let mut h = paused();
    h.advance(60_000);
    let held = link_frame_in_flight(&mut h);
    let id = h.console_only(cmd("$FE")).unwrap();
    h.set_console_limits(ConsoleLimits {
        reset_latch: true,
        ..LIMITS
    });
    deliver(&mut h, held);
    h.pump();
    assert_eq!(outcome(&h, id).result, refused(ConsoleRefused::Busy));
    assert!(h.console_sent.is_empty());
    assert_eq!(h.ctl.state, 0xFE);
}

/// Change `m2-ota-not-while-charging`, design D2 "Debug console": while the charger's
/// firmware update gate is closed, `$FE`, `$FD` and `$FR` are refused `firmware_update` at
/// submit and at the pick; reads, `$FS` and `$SC a V` keep their own rules. The factory reset
/// latch is checked first.
#[test]
fn run_state_wakes_refused_during_an_update_hold() {
    let held_limits = ConsoleLimits {
        update_hold: true,
        ..LIMITS
    };
    let mut h = paused();
    h.advance(60_000);
    h.set_console_limits(held_limits);
    for set in ["$FE", "$FD", "$FR"] {
        assert_eq!(
            refusal(h.console(set)),
            refused(ConsoleRefused::FirmwareUpdate),
            "{set}"
        );
    }
    assert!(h.console_sent.is_empty());
    assert_eq!(h.ctl.state, 0xFE);
    assert!(h.console("$GE").is_ok(), "reads stay allowed");
    h.advance(2000);
    assert!(
        h.console("$SC 10 V").is_ok(),
        "volatile current: its own rules"
    );
    h.advance(10_000);
    assert!(h.console("$FS").is_ok(), "sleep: its own rules");
    h.advance(10_000);
    assert_eq!(h.console_bodies(), ["GE", "SC 10 V", "FS"]);

    // The reset latch wins: `busy`, as before this change.
    let mut h = paused();
    h.advance(60_000);
    h.set_console_limits(ConsoleLimits {
        reset_latch: true,
        ..held_limits
    });
    assert_eq!(refusal(h.console("$FE")), refused(ConsoleRefused::Busy));

    // The hold is raised between submit and pick.
    for set in ["$FE", "$FD", "$FR"] {
        let mut h = paused();
        h.advance(60_000);
        let in_flight = link_frame_in_flight(&mut h);
        let id = h.console_only(cmd(set)).unwrap();
        h.set_console_limits(held_limits);
        deliver(&mut h, in_flight);
        h.pump();
        assert_eq!(
            outcome(&h, id).result,
            refused(ConsoleRefused::FirmwareUpdate),
            "{set}"
        );
        assert!(h.console_sent.is_empty(), "{set}");
        assert_eq!(h.ctl.state, 0xFE, "{set}");
    }
}

/// Change `m4-rfid`, design D3: without a permission `$FE` is refused `rfid` at submit and at the
/// pick, and only it. `$FD` relays nothing, and the pause that follows an `$FR` is the charger's.
#[test]
fn an_enable_is_refused_without_a_badge() {
    let closed = ConsoleLimits {
        rfid_closed: true,
        ..LIMITS
    };
    let mut h = paused();
    h.advance(60_000);
    h.set_console_limits(closed);
    assert_eq!(refusal(h.console("$FE")), refused(ConsoleRefused::Rfid));
    assert!(h.console_sent.is_empty());
    for own_rules in ["$GE", "$SC 10 V", "$FS", "$FD", "$FR"] {
        let mut h = paused();
        h.advance(60_000);
        let free = h.console(own_rules);
        let mut h = paused();
        h.advance(60_000);
        h.set_console_limits(closed);
        assert_eq!(h.console(own_rules), free, "{own_rules}");
        assert_eq!(free, Ok(1), "{own_rules}");
        assert_eq!(h.console_bodies(), [&own_rules[1..]]);
    }

    // The permission ends between submit and pick.
    let mut h = paused();
    h.advance(60_000);
    let in_flight = link_frame_in_flight(&mut h);
    let id = h.console_only(cmd("$FE")).unwrap();
    h.set_console_limits(closed);
    deliver(&mut h, in_flight);
    h.pump();
    assert_eq!(outcome(&h, id).result, refused(ConsoleRefused::Rfid));
    assert!(h.console_sent.is_empty());
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn second_console_command_is_busy() {
    let mut h = charging();
    let held = link_frame_in_flight(&mut h);
    let first = h.console_only(cmd("$GE")).unwrap();
    assert_eq!(
        refusal(h.console_only(cmd("$GV"))),
        refused(ConsoleRefused::Busy)
    );
    deliver(&mut h, held);
    h.pump();
    assert!(matches!(outcome(&h, first).result, ConsoleResult::Ok(_)));
}

#[test]
fn capacity_rise_between_submit_and_pick_refuses_the_resume() {
    let mut h = paused();
    // A cap above Nova's 16 A: the controller's own 20 A is not lowered under the pause.
    h.set_console_limits(ConsoleLimits {
        permitted_ma: 32_000,
        ..LIMITS
    });
    h.advance(60_000);
    // A fresh capacity reading, so the `$FE` is judged at submit.
    h.link.request_status_now(h.now);
    h.inject(&line("AT fe 03 16 0000"));
    let held = link_frame_in_flight(&mut h);
    let id = h.console_only(cmd("$FE")).expect("16 A ≤ 16 A");
    deliver(&mut h, held);
    h.inject(&line("AT fe 03 20 0000"));
    assert_eq!(
        outcome(&h, id).result,
        refused(ConsoleRefused::CapacityMismatch)
    );
    assert!(h.console_sent.is_empty());
}

#[test]
fn link_lost_between_submit_and_pick() {
    let cfg = LinkConfig {
        failures_for_down: 1,
        ..LinkConfig::default()
    };
    let mut h = Harness::new(cfg, FakeController::charging_v9());
    h.core = Some(RUN_16);
    h.start();
    h.set_console_limits(LIMITS);
    h.advance(100);
    let held = link_frame_in_flight(&mut h);
    let id = h.console_only(cmd("$SC 20 V")).unwrap();
    drop(held);
    h.ctl.mute = true;
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    assert_eq!(outcome(&h, id).result, ConsoleResult::LinkLost);
    assert!(h.console_sent.is_empty());
}

#[test]
fn scenario_restart_refused_while_charging() {
    let mut h = charging();
    assert_eq!(refusal(h.console("$FR")), refused(ConsoleRefused::Charging));
    h.advance(1000);
    assert!(h.ctl.restarts_requested.is_empty());
    assert!(h.console_sent.is_empty());
}

#[test]
fn scenario_restart_while_idle() {
    for boot_after_ms in [5000, CONSOLE_RESTART_WAIT_MS + 1000] {
        let mut h = idle();
        let id = h.console("$FR").expect("accepted while idle");
        assert_eq!(h.console_bodies(), ["FR"]);
        let fr_at = h.console_sent[0].at_ms;
        assert_eq!(h.ctl.restarts_requested, [fr_at]);
        // The controller reboots: silent until its boot line.
        h.ctl.mute = true;
        h.advance(boot_after_ms - 1);
        if boot_after_ms > CONSOLE_RESTART_WAIT_MS {
            let o = outcome(&h, id);
            assert_eq!(o.result, ConsoleResult::Unconfirmed);
            assert_eq!(o.effect, ConsoleEffect::Restored);
            let ended = h
                .console_outcomes
                .iter()
                .find(|(_, o)| o.id == id)
                .unwrap()
                .0;
            assert_eq!(ended, fr_at + CONSOLE_RESTART_WAIT_MS);
        } else {
            assert!(h.console_outcome(id).is_none(), "waiting for `$AB`");
        }
        h.advance(1);
        h.ctl.mute = false;
        let from = h.sent.len();
        let boot = h.ctl.boot(h.now, false);
        h.inject(&boot);
        if boot_after_ms <= CONSOLE_RESTART_WAIT_MS {
            assert_eq!(outcome(&h, id).result, ok(""));
        }
        h.advance(3000);
        let after = h.bodies_from(from);
        // The target in force first, then the resync, the boot lock released last.
        assert!(after[0].starts_with("SC "), "{after:?}");
        let gs = after.iter().position(|b| *b == "GS").expect("resync");
        let sb = after
            .iter()
            .position(|b| *b == "SB")
            .expect("lock released");
        assert!(sb > gs, "{after:?}");
        for step in ["GV", "GY", "GE", "GC"] {
            let i = after.iter().position(|b| *b == step).expect(step);
            assert!(i < gs, "{after:?}");
        }
        assert_eq!(h.link.health(), Health::Up);
        assert_eq!(h.console_sent.len(), 1);
    }
}

// ---- 2.3 restore matrix -----------------------------------------------------------------

#[test]
fn scenario_current_restored() {
    for at_events in [false, true] {
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = at_events;
        let mut h = Harness::started(ctl, Some(RUN_16));
        h.set_console_limits(LIMITS);
        h.advance(100);
        let from = h.sent.len();
        let id = h.console("$SC 24 V").unwrap();
        let o = outcome(&h, id);
        assert_eq!(o.result, ok("24"));
        assert_eq!(o.effect, ConsoleEffect::Restored);
        let reply_at = h.now;
        h.advance(2000);
        let i = h.sent[from..]
            .iter()
            .position(|s| s.body == "SC 16 V")
            .map(|i| i + from)
            .expect("Nova restores 16 A");
        assert!(h.sent[i].at_ms <= reply_at + 2000);
        assert_eq!(
            h.reapplied,
            [(i, id)],
            "tagged as the re-apply, $AT {at_events}"
        );
        assert_eq!(h.ctl.capacity_a, 16);
    }
}

/// Code review item 3: a console raise that the controller clamped to the target leaves
/// nothing to restore, so no later reconcile frame is tagged as its re-apply.
#[test]
fn console_raise_clamped_to_the_target_arms_no_reapply() {
    let mut h = charging();
    h.ctl.override_next("SC", Override::Ok("16"));
    let id = h.console("$SC 24 V").unwrap();
    assert_eq!(outcome(&h, id).result, ok("16"));
    assert_eq!(outcome(&h, id).effect, ConsoleEffect::Restored);
    // Nova lowers its own target within the 10 s window: not a re-apply.
    let from = h.sent.len();
    h.core = Some(TargetKind::Run {
        current_a: 10,
        start: Start::Unlock,
    });
    h.advance(2000);
    assert!(h.bodies_from(from).contains(&"SC 10 V"));
    assert!(h.reapplied.is_empty(), "{:?}", h.reapplied);
}

#[test]
fn scenario_resume_against_a_pause() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.set_console_limits(LIMITS);
    h.core = Some(TargetKind::Pause);
    h.advance(62_000);
    assert_eq!(h.ctl.state, 0xFE);
    let from = h.sent.len();
    let id = h.console("$FE").unwrap();
    h.advance(2000);
    let o = outcome(&h, id);
    assert!(matches!(o.result, ConsoleResult::Ok(_)));
    assert_eq!(o.effect, ConsoleEffect::Restored);
    let woke = h
        .ctl
        .transitions
        .iter()
        .rev()
        .find(|t| t.from == 0xFE)
        .expect("woken by the console");
    assert_eq!(woke.cause, link_support::Cause::Console);
    let fs = h.sent[from..]
        .iter()
        .position(|s| s.body == "FS")
        .map(|i| i + from)
        .expect("Nova pauses again");
    assert!(h.sent[fs].at_ms <= woke.at_ms + 2000);
    assert_eq!(h.reapplied, [(fs, id)]);
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn scenario_disable_is_not_undone() {
    let mut h = idle();
    let from = h.sent.len();
    let id = h.console("$FD").unwrap();
    let o = outcome(&h, id);
    assert!(matches!(o.result, ConsoleResult::Ok(_)));
    assert_eq!(o.effect, ConsoleEffect::NotUndone);
    h.advance(60_000);
    assert_eq!(h.ctl.state, 0xFF);
    assert!(
        !h.bodies_from(from)
            .iter()
            .any(|b| matches!(*b, "FS" | "FE")),
        "nothing to a disabled controller"
    );
    // A console `$FE` 60 s later enables it again (through 0x00 for 250 ms).
    let id = h.console("$FE").expect("accepted");
    h.advance(400);
    assert!(matches!(outcome(&h, id).result, ConsoleResult::Ok(_)));
    assert_eq!(h.ctl.state, 0x01);
}

/// The remaining rows of the design D6 matrix: what `effect` each console command gets
/// from the target in force.
#[test]
fn console_effect_per_restore_row() {
    let effect = |h: &mut Harness, text: &str| {
        h.advance(61_000);
        let id = h.console(text).unwrap_or_else(|o| panic!("{text}: {o:?}"));
        h.advance(100);
        h.console_outcome(id)
            .unwrap_or_else(|| panic!("{text}: {:?} {:?}", h.console_bodies(), h.link))
            .effect
    };
    let mut h = charging();
    assert_eq!(
        effect(&mut h, "$SC 10 V"),
        ConsoleEffect::Kept,
        "below the target"
    );
    assert_eq!(effect(&mut h, "$GE"), ConsoleEffect::None);
    assert_eq!(effect(&mut h, "$FP 0 0 hi"), ConsoleEffect::None);
    assert_eq!(effect(&mut h, "$FB 3"), ConsoleEffect::None);
    assert_eq!(effect(&mut h, "$FS"), ConsoleEffect::Kept, "run, no wake");
    // The controller sleeps; a console `$FE` on a run target keeps it running.
    assert_eq!(effect(&mut h, "$FE"), ConsoleEffect::Kept, "run");
    let mut h = paused();
    assert_eq!(effect(&mut h, "$SC 10 V"), ConsoleEffect::Kept, "pause");
    // `$FR` ends with its `$AB`: its effect is known from the send.
    let mut h = idle();
    h.advance(61_000);
    h.console("$FR").unwrap();
    assert_eq!(
        h.link.console_sending().map(|c| c.effect),
        Some(ConsoleEffect::Restored)
    );

    // Boot lock still held: `$FE` only arms a start.
    let mut ctl = FakeController::idle_v9();
    ctl.state = 0xFE;
    ctl.awake_state = 0x01;
    ctl.boot_locked = true;
    let mut h = Harness::started(
        ctl,
        Some(TargetKind::Run {
            current_a: 16,
            start: Start::Hold,
        }),
    );
    h.set_console_limits(LIMITS);
    assert_eq!(effect(&mut h, "$FE"), ConsoleEffect::Kept, "boot lock held");
    assert!(h.ctl.boot_locked);
}

/// A paused unit, right after a regular `$GS` (the next one is about 5 s away), with no
/// console frame for the last 60 s.
fn paused_after_a_gs(at_events: bool) -> Harness {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = at_events;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.set_console_limits(LIMITS);
    h.core = Some(TargetKind::Pause);
    h.advance(62_000);
    assert_eq!(h.ctl.state, 0xFE);
    let from = h.sent.len();
    h.advance_until(10_000, |h| h.sent[from..].iter().any(|s| s.body == "GS"));
    h
}

/// The frames the controller received from `from_ms` on (link and console), in order.
fn received_from(h: &Harness, from_ms: u64) -> Vec<&str> {
    h.ctl
        .log
        .iter()
        .filter(|(at, _)| *at >= from_ms)
        .map(|(_, body)| body.as_str())
        .collect()
}

/// Asserts the controller never charges above 16 A while the test advances `ms`.
fn never_above_16_a(h: &mut Harness, ms: u64) {
    for _ in 0..ms / 50 {
        h.advance(50);
        assert!(
            !(h.ctl.state == 0x03 && h.ctl.capacity_a > 16),
            "closed at {} A under the pause at {}",
            h.ctl.capacity_a,
            h.now
        );
    }
}

/// Design D6 R2, rule (a) and decision B: after a console `$FE` under a pause the link
/// reads the state at once. The real `Enable()` passes through 0x00 for 250 ms, so that
/// reading shows 0x00: not asleep, the link reads it again after the 1000 ms retry spacing
/// and pauses it. Nova's `$FS` lands within one exchange plus 1000 ms of the `$FE`, even
/// when the controller sends no `$AT` (v8.2, or a lost line).
#[test]
fn resume_against_a_pause_without_at_is_read_back_at_once() {
    let mut h = paused_after_a_gs(false);
    let id = h.console("$FE").unwrap();
    let fe = h.console_sent.last().expect("the console $FE").at_ms;
    h.advance(6000);
    assert!(matches!(outcome(&h, id).result, ConsoleResult::Ok(_)));
    let received = received_from(&h, fe);
    let at = received.iter().position(|b| *b == "FE").expect("the $FE");
    assert_eq!(received.get(at + 1), Some(&"GS"), "read back: {received:?}");
    let zero = h.ctl.transitions.iter().rev().find(|t| t.to == 0x00);
    assert_eq!(zero.map(|t| (t.from, t.at_ms)), Some((0xFE, fe)));
    let fs = h
        .sent
        .iter()
        .find(|s| s.body == "FS" && s.at_ms >= fe)
        .expect("Nova pauses again");
    assert!(
        fs.at_ms <= fe + u64::from(h.link.config().reply_timeout_ms) + 1000,
        "$FS at {} after the $FE at {fe}",
        fs.at_ms
    );
    assert_eq!(h.ctl.state, 0xFE);
}

/// Decision B on its own: a pause whose read-back shows 0x00 (the controller woken by
/// anything) is enforced: one more `$GS` after the retry spacing, then `$FS` if it still
/// is not asleep. Without `$AT`, the 0x00 would otherwise stand until the next `$GS` poll.
#[test]
fn scenario_pause_read_as_unknown_is_enforced() {
    let mut h = paused_after_a_gs(false);
    // Woken outside Nova (as by a console `$FE`), read before `Update()` leaves 0x00.
    let fe = h.ctl.on_frame_chunks(h.now, &line("FE :7F"));
    assert!(!fe.is_empty());
    assert_eq!(h.ctl.state, 0x00);
    let from = h.sent.len();
    h.link.request_status_now(h.now);
    h.pump();
    assert_eq!(h.link.snapshot().state.map(|o| o.value), Some(0x00));
    let read_ms = h.now;
    h.advance(999);
    assert_eq!(h.bodies_from(from), ["GS"], "not before the retry spacing");
    h.advance(1 + u64::from(h.link.config().reply_timeout_ms));
    let control: Vec<&str> = h
        .bodies_from(from)
        .into_iter()
        .filter(|b| matches!(*b, "GS" | "FS"))
        .collect();
    assert_eq!(control, ["GS", "GS", "FS"]);
    assert!(h.sent[from + 2].at_ms <= read_ms + 1000 + 100);
    assert_eq!(h.ctl.state, 0xFE);
}

/// Spec "Console current after a console resume under a pause" (design D5 `$SC` under a
/// target other than run): a console `$SC 10 V` 1000 ms after a console `$FE` under a pause
/// is written only after a state reading received after its pick shows the controller
/// sleeping. The `$FE` leaves 0x00 first (passed by the old rule), then closes the relay;
/// Nova's `$FS` follows, and the console current never reaches the closed relay.
#[test]
fn scenario_console_current_after_a_console_resume_under_a_pause() {
    for at_events in [false, true] {
        let mut h = paused_after_a_gs(at_events);
        let from = h.sent.len();
        let fe_id = h.console("$FE").unwrap();
        assert_eq!(h.sent[from].body, "GS", "the state read of the pick");
        assert!(matches!(outcome(&h, fe_id).result, ConsoleResult::Ok(_)));
        assert_eq!(h.link.snapshot().state.map(|o| o.value), Some(0x00));
        h.advance(1000);
        let id = h.console("$SC 10 V").unwrap();
        never_above_16_a(&mut h, 10_000);
        assert!(
            h.sent[from..].iter().any(|s| s.body == "FS"),
            "paused again: {:?}",
            h.bodies_from(from)
        );
        let o = outcome(&h, id);
        let sc = h
            .console_sent
            .iter()
            .find(|c| c.id == id)
            .expect("written once the sleep is read");
        assert!(matches!(o.result, ConsoleResult::Ok(_)), "{o:?}");
        assert_eq!(o.effect, ConsoleEffect::Kept);
        let fs = h.sent[from..].iter().find(|s| s.body == "FS").unwrap();
        assert!(sc.at_ms >= fs.at_ms, "after Nova's $FS");
        assert_eq!(h.ctl.state, 0xFE);
    }
}

/// Spec "Console current while a pause is not applied yet" (code review of round 2,
/// decision A): charging at 16 A, the target turns to a pause and Nova's `$FS` is lost (its
/// re-send waits for the rate limit), or the `$GS` the pause needs first fails (its retry
/// spacing runs). A console `$SC 10 V` then reads the state at its pick, finds the
/// controller active and waits; it is never written to the closed relay, and goes out once
/// Nova's pause is read. A raise above 16 A is refused outright (decision 2).
#[test]
fn scenario_console_current_while_a_pause_is_not_applied_yet() {
    for lost in ["FS", "GS"] {
        let mut h = charging();
        if lost == "GS" {
            // The reading ages past `status_ms + reply_timeout_ms`: the pause reads first.
            h.ctl.override_next("GS", Override::Mute);
            let from = h.sent.len();
            h.advance_until(20_000, |h| h.sent[from..].iter().any(|s| s.body == "GS"));
            h.advance(u64::from(h.link.config().reply_timeout_ms));
            h.ctl.override_next("GS", Override::Mute);
        } else {
            h.ctl.override_next("FS", Override::Mute);
        }
        h.core = Some(TargetKind::Pause);
        h.refresh_core();
        h.pump();
        assert_eq!(h.ctl.state, 0x03, "{lost} lost: still charging");
        assert_eq!(
            refusal(h.console("$SC 24 V")),
            refused(ConsoleRefused::AboveInstallerMax)
        );
        let id = h.console("$SC 10 V").expect("judged at the pick");
        never_above_16_a(&mut h, 4000);
        assert_eq!(h.ctl.state, 0xFE, "{lost}: paused in the end");
        if let Some(sc) = h.console_sent.iter().find(|c| c.id == id) {
            let fs_ok = h
                .ctl
                .transitions
                .iter()
                .find(|t| t.to == 0xFE)
                .expect("the pause");
            assert!(sc.at_ms >= fs_ok.at_ms, "{lost}: written before the pause");
        } else {
            assert_eq!(outcome(&h, id).result, ConsoleResult::Expired, "{lost}");
        }
    }
}

/// Spec "Console current on an unknown state waits" (decision A): under a pause a console
/// `$SC` read as 0x00 at its pick (a
/// controller in `Init()` after a reboot, or held by its boot lock, whose relay may close
/// once it goes on) waits. Nova reads the 0x00 again and pauses it. That sleep repeats the
/// last `$AT` sent, so none comes, and no reading shows it before the send deadline: the
/// `$SC` expires, never written.
#[test]
fn scenario_console_current_on_an_unknown_state_waits() {
    let mut h = paused();
    h.ctl.at_events = true;
    h.advance(1000);
    h.ctl.state = 0x00;
    let id = h.console("$SC 10 V").expect("judged at the pick");
    assert_eq!(h.link.snapshot().state.map(|o| o.value), Some(0x00));
    h.advance(3000);
    assert!(
        h.sent.iter().any(|s| s.body == "FS"),
        "Nova pauses the 0x00"
    );
    assert_eq!(h.ctl.state, 0xFE);
    assert!(h.console_sent.is_empty(), "never written");
    assert_eq!(outcome(&h, id).result, ConsoleResult::Expired);
    assert_eq!(h.ctl.capacity_a, 16);
}

/// Decision C: a console run-state command reads the state at its pick, even with a
/// reading that is still fresh by the link's own bound. Here the car closed the relay
/// without an `$AT` since that reading: `$FD` is refused, never written while charging.
#[test]
fn scenario_run_state_command_reads_the_state_when_picked() {
    let mut ctl = FakeController::idle_v9();
    ctl.at_events = false;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.set_console_limits(LIMITS);
    h.advance(100);
    let from = h.sent.len();
    h.advance_until(10_000, |h| h.sent[from..].iter().any(|s| s.body == "GS"));
    assert_eq!(h.link.snapshot().state.map(|o| o.value), Some(0x01));
    h.ctl.state = 0x03;
    let from = h.sent.len();
    let id = h
        .console_only(cmd("$FD"))
        .expect("the fresh reading shows state A");
    h.pump();
    assert_eq!(h.bodies_from(from).first(), Some(&"GS"));
    assert_eq!(outcome(&h, id).result, refused(ConsoleRefused::Charging));
    assert!(h.console_sent.is_empty());
}

/// Decision E: a console `$SC 10 V` under a pause whose reply is lost (and whose capacity
/// read fails too) leaves the controller's capacity unknown. Nova's own `$SC 16 V` goes out
/// before any `$FE`: at once under the pause (round 5 decision 1), and in any case before
/// the wake target's `$FE`.
#[test]
fn scenario_lost_current_reply_before_a_resume() {
    let mut h = paused();
    h.advance(1000);
    h.ctl.override_next("SC", Override::ReplyLost);
    h.ctl.override_next("GC", Override::Mute);
    let id = h.console("$SC 10 V").expect("accepted");
    let from = h.sent.len();
    h.advance_until(3000, |h| h.console_outcome(id).is_some());
    assert_eq!(outcome(&h, id).result, ConsoleResult::Unconfirmed);
    assert!(h.ctl.capacity_a <= 16, "applied, then Nova's");
    // The capacity is unknown under a pause: Nova's cap goes out at once as a decrease
    // (round 5 decision 1), ahead of the capacity read.
    assert_eq!(h.bodies_from(from).first(), Some(&"SC 16 V"));
    // The wake target arrives while that read is in flight; it gets no answer.
    h.core = Some(TargetKind::Run {
        current_a: 16,
        start: Start::Wake,
    });
    h.refresh_core();
    h.advance(u64::from(h.link.config().reply_timeout_ms) + 10);
    let bodies = h.bodies_from(from);
    let sc = bodies
        .iter()
        .position(|b| *b == "SC 16 V")
        .expect("$SC 16 V");
    let fe = bodies.iter().position(|b| *b == "FE").expect("$FE");
    assert!(sc < fe, "{bodies:?}");
    h.advance(1000);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0x03, 16));
    let closed = h
        .ctl
        .transitions
        .iter()
        .rev()
        .find(|t| t.to == 0x03)
        .unwrap();
    assert_eq!(closed.cause, link_support::Cause::Nova);
}

/// Decision E (found by the starvation property): a console `$SC 32 V` above the 16 A run
/// target whose reply is lost leaves the controller's capacity unknown, so Nova's
/// `$SC 16 V` goes out as a decrease, before the pulse that fell due during that exchange.
#[test]
fn lost_console_current_reply_restored_before_a_due_pulse() {
    let mut h = charging();
    let exchange_ms = u64::from(h.link.config().reply_timeout_ms);
    let pulse_ms = u64::from(h.link.config().heartbeat_interval_s) * 1000 / 3;
    let last_pulse = h
        .sent
        .iter()
        .rev()
        .find(|s| s.body == "SY")
        .expect("pulsing");
    let pulse_due = last_pulse.at_ms + pulse_ms;
    h.advance((pulse_due - 1500).saturating_sub(h.now));
    h.ctl.override_next("SC", Override::ReplyLost);
    let from = h.sent.len();
    let id = h.console("$SC 32 V").expect("accepted");
    let sent_ms = h.console_sent.last().expect("written").at_ms;
    assert_eq!(h.ctl.capacity_a, 32, "the controller ran it");
    assert!(
        sent_ms + exchange_ms > pulse_due,
        "a pulse falls due before it times out"
    );
    h.advance_until(3000, |h| h.console_outcome(id).is_some());
    assert_eq!(outcome(&h, id).result, ConsoleResult::Unconfirmed);
    let failed_ms = h.now;
    let mut above_until = failed_ms;
    for _ in 0..60 {
        h.advance(50);
        if h.ctl.capacity_a > 16 {
            above_until = h.now;
        }
    }
    assert_eq!(
        h.bodies_from(from).first(),
        Some(&"SC 16 V"),
        "{:?}",
        h.bodies_from(from)
    );
    assert!(
        above_until <= failed_ms + exchange_ms,
        "above 16 A until {above_until}, unknown from {failed_ms}"
    );
    assert_eq!(h.ctl.capacity_a, 16);
}

/// Code review item 6: no capacity reading can land between a console `$SC` and its reply
/// (one frame in flight); a link `$GC` that timed out and answers late, in that window, is
/// stale and ignored, so the printed value is used.
#[test]
fn console_current_reply_used_after_a_late_capacity_reply() {
    let mut h = charging();
    h.ctl.override_next("GC", Override::Mute);
    let from = h.sent.len();
    h.advance_until(20_000, |h| h.sent[from..].iter().any(|s| s.body == "GC"));
    let gc_seq = h.sent[from..].iter().find(|s| s.body == "GC").unwrap().seq;
    h.advance(u64::from(h.link.config().reply_timeout_ms));
    let id = h.console_only(cmd("$SC 24 V")).unwrap();
    let reply = take_frame(&mut h);
    assert_eq!(h.console_sent.last().map(|c| c.id), Some(id));
    let readings = h.link.snapshot().capacity_a;
    h.receive(&line(&format!("OK 6 80 16 32 :{gc_seq:02X}")));
    assert_eq!(h.link.snapshot().capacity_a, readings, "late reply ignored");
    let from = h.sent.len();
    deliver(&mut h, reply);
    assert_eq!(h.link.snapshot().capacity_a.unwrap().value, 24);
    h.pump();
    assert_eq!(outcome(&h, id).result, ok("24"));
    // Printed value used: lowered back at once, no capacity read first.
    assert_eq!(h.bodies_from(from).first(), Some(&"SC 16 V"));
}
