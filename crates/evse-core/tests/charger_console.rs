//! Change `m1-debug-console` task 2.5: the debug console through the [`Charger`], which
//! hands the link its installer maximum, effective cap, reset latch and the end of its off
//! window on every turn (design D5), and keeps its own latches out of the console's frames
//! (D6). Oracles: the fake controller's ground truth and the frames written. L1.
//!
//! [`Charger`]: evse_core::charger::Charger
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, ChargerHarness, EXTERNAL};
use evse_core::charger::{ChargeStatus, Command, PauseCause, MIN_OFF_MS};
use evse_core::constraints::{CapSource, ControllerTarget};
use link_support::{Cause, FakeController, FrontButton, Override};
use proptest::prelude::*;
use rapi::link::{
    ConsoleEffect, ConsoleRefused, ConsoleRequest, ConsoleResult, Health, Start, TargetKind,
    CONSOLE_SEND_WINDOW_MS,
};
use rapi::ConsoleCommand;

fn charging() -> ChargerHarness {
    ChargerHarness::started(FakeController::charging_v9(), 32_000)
}

/// The result of console request `text`: at once when it ended at submit, else once the
/// exchange (and any refresh read first) is done.
fn console_result(h: &mut ChargerHarness, text: &str) -> ConsoleResult {
    match h.console(text) {
        Err(outcome) => outcome.result,
        Ok(id) => {
            h.advance_until(5000, |h| h.console_outcome(id).is_some());
            h.console_outcome(id).unwrap().result
        }
    }
}

/// A console read during a charge changes no event, snapshot field, state or target, even
/// when its reply shows a controller that changed behind Nova's back.
#[test]
fn console_read_during_a_charge_changes_no_event_snapshot_or_target() {
    for (text, shows) in [("$GS", "fe"), ("$GC", "6 80 20 10"), ("$GE", "20 ")] {
        let mut h = charging();
        h.advance(2000);
        let state = h.ch.state(h.now);
        let snapshot = h.ch.link().snapshot().clone();
        let target = h.target();
        let events = h.events.len();
        let sent = h.sent.len();
        // Unseen by Nova: no `$AT`, and the link reads nothing in this ms.
        h.ctl.state = 0xFE;
        h.ctl.capacity_a = 20;
        h.ctl.eeprom_max_a = 10;
        let id = h.console(text).unwrap();
        assert_eq!(h.console_bodies(), [&text[1..]], "{text} sent in this ms");
        let outcome = h.console_outcome(id).unwrap();
        let ConsoleResult::Ok(reply) = &outcome.result else {
            panic!("{text}: {outcome:?}");
        };
        assert!(reply.starts_with(shows), "{text} reply {reply}");
        assert_eq!(outcome.effect, ConsoleEffect::None);
        assert_eq!(h.ch.state(h.now), state, "{text}");
        assert_eq!(*h.ch.link().snapshot(), snapshot, "{text}");
        assert_eq!(h.target(), target, "{text}");
        assert_eq!(h.events.len(), events, "{text}: {:?}", &h.events[events..]);
        assert_eq!(h.sent.len(), sent, "{text}: no frame of Nova's");
    }
}

/// Spec "Sleep on a wake target is kept": the charger latches the console's sleep as an
/// external stop, so Nova sends no `$FE` until a user resume. A wake target lasts until
/// Nova's `$FE` is answered (the decision is then consumed, run state D5) and the console
/// is picked only with nothing in flight, so what keeps any later wake target from
/// re-sending `$FE` is that latch: the start policy turns to `Hold`.
#[test]
fn scenario_sleep_on_a_wake_target_is_kept() {
    let mut h = charging();
    h.command(Command::Pause).unwrap();
    h.advance(2 * MIN_OFF_MS);
    h.command(Command::Resume).unwrap();
    h.advance_until(5000, |h| h.ctl.state == 0x03);
    let fe = h.count(0, "FE");
    assert_eq!(fe, 1, "Nova resumed the charge");
    let id = h.console("$FS").unwrap();
    let outcome = h.console_outcome(id).unwrap();
    assert!(
        matches!(outcome.result, ConsoleResult::Ok(_)),
        "{outcome:?}"
    );
    assert_eq!(outcome.effect, ConsoleEffect::Kept);
    assert_eq!(h.ctl.state, 0xFE);
    h.advance(3 * MIN_OFF_MS);
    assert_eq!(
        h.count(0, "FE"),
        fe,
        "no `$FE` of Nova's: {:?}",
        h.bodies_from(0)
    );
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), EXTERNAL);
    assert!(matches!(
        h.target(),
        Some(TargetKind::Run {
            start: Start::Hold,
            ..
        })
    ));
    // A user resume ends it.
    h.command(Command::Resume).unwrap();
    h.advance_until(5000, |h| h.ctl.state == 0x03);
    assert_eq!(h.count(0, "FE"), fe + 1);
}

/// Spec "Minimum off time kept", through the charger's off window: the user paused 10 s
/// ago, so a console `$FE` is refused `too_soon` with about 20 s left (the window runs from
/// the later of Nova's `$FS` and the sleep reading) and nothing written.
#[test]
fn scenario_minimum_off_time_kept() {
    let mut h = charging();
    h.command(Command::Pause).unwrap();
    assert_eq!(h.ctl.state, 0xFE);
    h.advance(10_000);
    let result = console_result(&mut h, "$FE");
    let ConsoleResult::Refused(ConsoleRefused::TooSoon { retry_after_s }) = result else {
        panic!("{result:?}");
    };
    assert!((20..=25).contains(&retry_after_s), "{retry_after_s} s");
    assert!(h.console_sent.is_empty());
    assert_eq!(h.ctl.state, 0xFE);
    // Once the window is over the same `$FE` is accepted: the refusal was the window's.
    h.advance(MIN_OFF_MS);
    let result = console_result(&mut h, "$FE");
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
}

/// Spec "Other cap lowered during a pause" and "Installer maximum lowered during a pause",
/// for every cap the charger knows (the match is exhaustive: a new source must be added
/// here). Nova applied 32 A, the user pauses, the cap drops: Nova applies it during the
/// pause (`m1-rapi-link-and-constraints` D3), so a console `$FE` 60 s later closes the relay
/// at the lowered cap at most.
#[test]
fn every_cap_lowered_during_a_pause_is_applied_before_a_console_resume() {
    for source in CapSource::ALL {
        let mut h = charging();
        assert_eq!(h.ctl.capacity_a, 32);
        h.command(Command::Pause).unwrap();
        let from = h.sent.len();
        let cap_a = match source {
            // The link is down: no console command at all.
            CapSource::CommsLoss => {
                h.ctl.mute = true;
                h.advance_until(60_000, |h| h.health() == Health::Down);
                let result = console_result(&mut h, "$FE");
                assert_eq!(result, ConsoleResult::Refused(ConsoleRefused::LinkNotReady));
                continue;
            }
            // The PP rating is read only in B or C: it cannot drop unseen while paused.
            // Not wired into the charger yet (`m2-load-shedding` group 3).
            CapSource::Cable | CapSource::LoadShedding => continue,
            // No current at all in mode Solar, which this charge is not in.
            CapSource::Solar => continue,
            CapSource::ControllerMax => {
                h.ctl.eeprom_max_a = 10;
                10
            }
            CapSource::Installer => {
                h.set_installer_max(16_000);
                16
            }
            CapSource::User => {
                h.command(Command::SetPermanentLimit { limit_ma: 10_000 })
                    .unwrap();
                10
            }
        };
        h.advance(2 * MIN_OFF_MS);
        let lowered = format!("SC {cap_a} V");
        assert!(
            h.bodies_from(from).contains(&lowered.as_str()),
            "{source:?}"
        );
        assert_eq!(h.ctl.capacity_a, cap_a, "{source:?}");
        let result = console_result(&mut h, "$FE");
        assert!(
            matches!(result, ConsoleResult::Ok(_)),
            "{source:?}: {result:?}"
        );
        h.advance(300);
        assert!(h.ctl.capacity_a <= cap_a, "{source:?}");
    }
}

/// Design D6 R2 `capacity_mismatch`, after decision 1: the controller raises its own current
/// during a pause (a temperature restore) above the 10 A Nova applied but within the cap:
/// Nova leaves it (no increase or decrease to make under the pause), and a console `$FE`
/// is refused.
#[test]
fn scenario_controller_raised_its_own_current_during_a_pause() {
    let mut h = charging();
    h.command(Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    h.advance(2000);
    assert_eq!(h.ctl.capacity_a, 10);
    h.command(Command::Pause).unwrap();
    h.command(Command::SetPermanentLimit { limit_ma: 32_000 })
        .unwrap();
    h.advance(2 * MIN_OFF_MS);
    h.ctl.capacity_a = 20;
    let result = console_result(&mut h, "$FE");
    assert_eq!(
        result,
        ConsoleResult::Refused(ConsoleRefused::CapacityMismatch)
    );
    assert!(!h.console_bodies().contains(&"FE"));
    assert_eq!(h.ctl.state, 0xFE);
}

/// The reset latch the charger gets each turn reaches the console guards (`busy`).
#[test]
fn console_set_refused_while_the_reset_latch_is_held() {
    let mut h = charging();
    h.hold_local_resume(true);
    let result = console_result(&mut h, "$SC 10 V");
    assert_eq!(result, ConsoleResult::Refused(ConsoleRefused::Busy));
    assert!(h.console_sent.is_empty());
    h.hold_local_resume(false);
    let result = console_result(&mut h, "$SC 10 V");
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
}

/// The installer maximum the charger holds reaches the console guards, also when lowered
/// in place.
#[test]
fn console_current_capped_at_the_installer_maximum_in_force() {
    let mut h = charging();
    h.set_installer_max(16_000);
    let result = console_result(&mut h, "$SC 24 V");
    assert_eq!(
        result,
        ConsoleResult::Refused(ConsoleRefused::AboveInstallerMax)
    );
    assert!(h.console_sent.is_empty());
    let result = console_result(&mut h, "$SC 16 V");
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
}

/// Charging through a 20 A cable (PP auto-ampacity), installer maximum 32 A.
fn charging_on_a_20_a_cable() -> ChargerHarness {
    let mut ctl = FakeController::idle_v9();
    ctl.pp_cable_a = Some(20);
    ctl.ge_flags |= 0x0040; // PP auto-ampacity active
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, 32_000);
    // The idle `$GC` poll records the maximum seen unplugged (link design D11).
    h.advance(31_000);
    h.ctl.awake_state = 0x03;
    h.ctl.state = 0x03;
    let at = h.ctl.at_line();
    h.inject(&at);
    h.advance(10_000);
    assert_eq!(h.ch.state(h.now).binding, CapSource::Cable);
    h
}

/// Spec "Current above the cable rating" (decision D): the cable (PP) cap is a hard
/// ceiling of a console current, like the installer maximum.
#[test]
fn scenario_current_above_the_cable_rating() {
    let mut h = charging_on_a_20_a_cable();
    let result = console_result(&mut h, "$SC 24 V");
    assert_eq!(
        result,
        ConsoleResult::Refused(ConsoleRefused::AboveInstallerMax)
    );
    assert!(h.console_sent.is_empty());
    h.advance(1000);
    let result = console_result(&mut h, "$SC 20 V");
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
    assert!(h.ctl.capacity_a <= 20);
}

/// A cable cap known but no longer fresh is not ignored: it counts at its safe value
/// (the charger's own resolution does the same), so a console current above it is refused.
#[test]
fn stale_cable_rating_still_caps_a_console_current() {
    let mut h = charging_on_a_20_a_cable();
    // The `$GC` polls are refused until the cable reading is stale.
    for _ in 0..1200 {
        if h.ch.state(h.now).permitted_ma == 6000 {
            break;
        }
        if h.ctl.pending_overrides() == 0 {
            h.ctl.override_next("GC", link_support::Override::Nk(""));
        }
        h.advance(100);
    }
    assert_eq!(
        h.ch.state(h.now).permitted_ma,
        6000,
        "the cable reading is stale"
    );
    assert_eq!(h.ch.state(h.now).binding, CapSource::Cable);
    assert_eq!(h.health(), Health::Up);
    let result = console_result(&mut h, "$SC 10 V");
    assert_eq!(
        result,
        ConsoleResult::Refused(ConsoleRefused::AboveInstallerMax)
    );
    assert!(h.console_sent.is_empty());
}

/// A request already past its send deadline is expired and changes nothing.
#[test]
fn console_request_past_its_deadline_is_expired() {
    use rapi::link::ConsoleRequest;
    use rapi::ConsoleCommand;
    let mut h = charging();
    let events = h.events.len();
    let request = ConsoleRequest {
        id: 7,
        command: ConsoleCommand::parse(b"$GS").unwrap(),
        send_by_ms: h.now,
    };
    let outcome = h.ch.console_submit(h.now, request).unwrap_err();
    assert_eq!(outcome.id, 7);
    assert_eq!(outcome.result, ConsoleResult::Expired);
    h.pump();
    assert!(h.console_sent.is_empty());
    assert_eq!(h.events.len(), events);
}

// ---- Console `$FE` against a user pause (L3 regression, 2026-12-16) ----------------------
//
// On the test charger (v8.2.3.EU, no vehicle) a console `$FE` answered `restored` against a
// user pause woke the controller straight into A: `Enable()` leaves 0x00 after 25 ms in A
// (`DELAY_STATE_TRANSITION_A`), so `$AT 01` came before the read-back `$GS`. The charger
// took that wake for a local resume (sleeping → active after Nova's accepted `$FS`, button
// not owned: `8.2.3.EU` was then read as untested, so its `$GE` flags were not read) and
// dropped the user pause: no `$FS`, the target turned to run.

/// How the console `$FE` exchange goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exchange {
    /// `$OK`, then the wake in wire order.
    Answered,
    /// Executed, its reply lost: the wake's `$AT` arrives while the frame is in flight, and
    /// the command ends `unconfirmed` at the reply timeout.
    ReplyLost,
    /// Executed, its reply lost, then the line is cut until the link is down (the wake's
    /// `$AT` is lost with it) and restored.
    LinkLost,
    /// Executed, its reply lost, then the controller reboots (`$AB`) before answering.
    Reboot,
}

/// The controller and line of one run of the scenario.
#[derive(Clone, Copy, Debug)]
struct Bench {
    /// The front button stays live (Nova does not own it), as on the test charger when the
    /// defect was found (`8.2.3.EU` was then read as untested). Otherwise a v9 whose button
    /// Nova owns.
    button_live: bool,
    /// Asleep when Nova starts: an external stop is latched (owner decision Q1).
    asleep_at_start: bool,
    /// The pilot state the controller wakes into: A (no vehicle), B or C.
    awake_state: u8,
    exchange: Exchange,
    /// After an answered `$FE`, the read-back `$GS` gets no reply.
    readback_lost: bool,
    /// Extra time before the console `$FE`, past the minimum off time.
    extra_wait_ms: u64,
    /// The controller wakes on the first `Update()` after `$FE`: its `$AT` trails the reply
    /// (or comes alone when the reply is lost).
    immediate_wake: bool,
    /// The controller's `$GS` round trip (tens of ms on v8.2 with its LCD).
    gs_latency_ms: u64,
}

impl Bench {
    /// The L3 bench run: v8.2.3 with a live button, no vehicle, `$FE` answered.
    fn l3() -> Bench {
        Bench {
            button_live: true,
            asleep_at_start: true,
            awake_state: 0x01,
            exchange: Exchange::Answered,
            readback_lost: false,
            extra_wait_ms: 1000,
            immediate_wake: false,
            gs_latency_ms: 0,
        }
    }
}

/// A run of the L3 capture: the user pauses, an installer sends `$FE` after the minimum off
/// time, the controller wakes (or reboots). Returns the harness 5 s after the line settled,
/// the index in `sent` from the console `$FE`, its request id, and the time Nova first read
/// the console's wake when it read it as it happened (line up).
fn console_fe_against_a_user_pause(b: Bench) -> (ChargerHarness, usize, u32, Option<u64>) {
    let mut ctl = FakeController::idle_v9();
    ctl.at_events = true;
    ctl.awake_state = b.awake_state;
    ctl.immediate_wake = b.immediate_wake;
    ctl.state = if b.asleep_at_start {
        0xFE
    } else {
        b.awake_state
    };
    if b.button_live {
        // As on the test charger before Nova owned its button: `$GE` shows the button
        // enabled and the takeover does not follow (`$FF B 0` answered, bit unchanged).
        ctl.version = "8.2.3.EU";
        ctl.ge_flags = 0x0021;
        ctl.button = FrontButton::Kept;
    }
    let mut h = ChargerHarness::started(ctl, 12_000);
    h.gs_latency_ms = b.gs_latency_ms;
    h.advance(30_000);
    assert_eq!(h.ch.state(h.now).button_owned, !b.button_live, "{b:?}");
    if b.asleep_at_start {
        assert_eq!(h.status(), EXTERNAL, "{b:?}");
    }
    let from_pause = h.sent.len();
    h.command(Command::Pause).unwrap();
    h.advance(2000);
    assert_eq!(h.count(from_pause, "FS"), 1, "{b:?}: Nova's pause");
    assert_eq!(h.ctl.state, 0xFE, "{b:?}");
    assert_eq!(h.ch.state(h.now).requested, ControllerTarget::Pause);
    h.advance(MIN_OFF_MS + b.extra_wait_ms);
    let from = h.sent.len();
    if b.exchange != Exchange::Answered {
        h.ctl.override_next("FE", Override::ReplyLost);
    }
    // Submit and exchange frames until the console `$FE` is sent, not further: the
    // controller's wake is delivered below in its wire order.
    let id = 1000;
    let request = ConsoleRequest {
        id,
        command: ConsoleCommand::Enable,
        send_by_ms: h.now + CONSOLE_SEND_WINDOW_MS,
    };
    h.ch.console_submit(h.now, request).unwrap();
    while !h.console_bodies().contains(&"FE") {
        assert!(h.step(), "{b:?}: the console `$FE` is sent");
    }
    let woke_seen = matches!(b.exchange, Exchange::Answered | Exchange::ReplyLost);
    match b.exchange {
        Exchange::Answered if b.awake_state == 0x01 && !b.readback_lost && !b.immediate_wake => {
            // As on the bench: the wake's `$AT 01` 25 ms after `$OK`, before the reply to
            // the read-back `$GS`.
            h.now = h.ctl.next_event_ms().expect("waking");
            h.ctl.tick(h.now);
            let at = h.ctl.take_wake_at();
            assert!(!at.is_empty(), "{b:?}: `$AT` of the wake");
            h.receive(&at);
            h.pump();
        }
        Exchange::Answered => {
            if b.readback_lost {
                h.ctl.override_next("GS", Override::Mute);
            }
            h.advance(400);
        }
        // The `$AT` of the wake comes 25 or 250 ms later, the frame still in flight.
        Exchange::ReplyLost => h.advance(400),
        Exchange::LinkLost => {
            h.ctl.mute = true;
            h.advance_until(60_000, |h| h.health() == Health::Down);
            h.ctl.mute = false;
            h.advance_until(60_000, |h| h.health() == Health::Up);
        }
        Exchange::Reboot => {
            h.advance(10);
            let boot = h.ctl.boot(h.now, false);
            h.inject(&boot);
        }
    }
    let woke_ms = woke_seen.then(|| {
        let woke = h
            .ctl
            .transitions
            .iter()
            .rev()
            .find(|t| t.from == 0x00 && t.to == b.awake_state)
            .expect("woken");
        assert_eq!(woke.cause, Cause::Console, "{b:?}");
        let fe_ms = h.console_sent.last().expect("console `$FE`").at_ms;
        *h.active_read_ms
            .iter()
            .find(|t| **t >= fe_ms)
            .unwrap_or_else(|| panic!("{b:?}: Nova read the wake"))
    });
    h.advance(5000);
    (h, from, id, woke_ms)
}

/// The user pause survives, the controller sleeps again, Nova sends no `$FE`, and the
/// answer is `restored`. When Nova read the wake as it happened, its `$FS` comes within
/// 2000 ms of that reading (spec "Resume against a pause") and is the console request's
/// re-apply. By construction: once the wake is read, `$FS` is the next frame picked (no
/// read-back `$GS` is left before it), so the worst case is a frame sent before the reading
/// whose reply is lost, i.e. the 2000 ms reply timeout from that frame's send. Raising
/// `reply_timeout_ms` above 2000 ms breaks the spec.
fn assert_pause_restored(h: &ChargerHarness, b: Bench, from: usize, id: u32, woke_ms: Option<u64>) {
    let outcome = h.console_outcome(id).expect("ended");
    let expected = match b.exchange {
        Exchange::Answered => matches!(outcome.result, ConsoleResult::Ok(_)),
        Exchange::ReplyLost => outcome.result == ConsoleResult::Unconfirmed,
        Exchange::LinkLost => matches!(
            outcome.result,
            ConsoleResult::Unconfirmed | ConsoleResult::LinkLost
        ),
        Exchange::Reboot => outcome.result == ConsoleResult::LinkLost,
    };
    assert!(expected, "{b:?}: {outcome:?}");
    assert_eq!(outcome.effect, ConsoleEffect::Restored, "{b:?}");
    let state = h.ch.state(h.now);
    assert_eq!(state.requested, ControllerTarget::Pause, "{b:?}");
    // A reboot before the wake was read leaves the stop latched at Nova's start: no active
    // state was read, and a reboot clears no latch (charge-control D5). The status shows
    // that stop; the pause target is the same.
    let fe_ms = h.console_sent.last().expect("console `$FE`").at_ms;
    let wake_read = h.active_read_ms.iter().any(|t| *t >= fe_ms);
    let status = if b.exchange == Exchange::Reboot && b.asleep_at_start && !wake_read {
        EXTERNAL
    } else {
        by_nova(PauseCause::UserPause)
    };
    assert_eq!(state.status, status, "{b:?}");
    assert_eq!(h.ctl.state, 0xFE, "{b:?}");
    assert_eq!(h.count(from, "FE"), 0, "{b:?}");
    let Some(woke_ms) = woke_ms else {
        return;
    };
    let fs = h
        .index_of(from, "FS")
        .unwrap_or_else(|| panic!("{b:?}: no `$FS` after the wake: {:?}", h.bodies_from(from)));
    assert!(
        h.sent[fs].at_ms <= woke_ms + 2000,
        "{b:?}: `$FS` at {} for a wake read at {woke_ms}",
        h.sent[fs].at_ms
    );
    assert!(h.reapplied.contains(&(fs, id)), "{b:?}: {:?}", h.reapplied);
    assert_eq!(h.count(from, "SB"), 0, "{b:?}");
}

/// Spec "Resume against a pause" (design D6 `$FE` row, `restored`) without a vehicle, as
/// on the L3 bench: with and without the external stop latched at Nova's start, with the
/// button owned by Nova or not.
#[test]
fn scenario_resume_against_a_pause_without_a_vehicle() {
    for button_live in [true, false] {
        for asleep_at_start in [true, false] {
            let b = Bench {
                button_live,
                asleep_at_start,
                ..Bench::l3()
            };
            let (h, from, id, woke_ms) = console_fe_against_a_user_pause(b);
            assert_pause_restored(&h, b, from, id, woke_ms);
        }
    }
}

/// Spec "Resume against a pause" with a vehicle in B: `Enable()` stays in 0x00 for 250 ms
/// and the read-back `$GS` shows it; when that read-back is lost, the first reading is the
/// wake's `$AT 02`, straight from sleeping, as without a vehicle.
#[test]
fn scenario_resume_against_a_pause_with_a_vehicle() {
    for button_live in [true, false] {
        for readback_lost in [false, true] {
            let b = Bench {
                button_live,
                awake_state: 0x02,
                readback_lost,
                ..Bench::l3()
            };
            let (h, from, id, woke_ms) = console_fe_against_a_user_pause(b);
            assert_pause_restored(&h, b, from, id, woke_ms);
        }
    }
}

/// Spec "Resume against a pause", the console `$FE`'s reply lost (safety review of the
/// fix): the wake's `$AT 01` arrives 25 ms later while the frame is still in flight. It is
/// the console's too, and Nova pauses again once the command ends `unconfirmed`.
#[test]
fn scenario_resume_against_a_pause_reply_lost() {
    let b = Bench {
        exchange: Exchange::ReplyLost,
        ..Bench::l3()
    };
    let (h, from, id, woke_ms) = console_fe_against_a_user_pause(b);
    assert_pause_restored(&h, b, from, id, woke_ms);
}

/// Safety re-pass case (b): the controller wakes on the first `Update()` after the console
/// `$FE`, whose reply is lost, so the wake's `$AT 01` arrives while the frame is in flight;
/// the controller's `$GS` takes 30 ms. Nova's `$FS` must not wait behind a read-back `$GS`
/// after the `$FE` times out: it is the next frame, within 2000 ms of reading the wake.
#[test]
fn scenario_resume_against_a_pause_immediate_wake_reply_lost() {
    let b = Bench {
        exchange: Exchange::ReplyLost,
        immediate_wake: true,
        gs_latency_ms: 30,
        ..Bench::l3()
    };
    let (h, from, id, woke_ms) = console_fe_against_a_user_pause(b);
    assert_pause_restored(&h, b, from, id, woke_ms);
    let fe = h.console_sent.last().unwrap().at_ms;
    let after: Vec<&str> = h.sent[from..]
        .iter()
        .filter(|s| s.at_ms > fe)
        .map(|s| s.body.as_str())
        .collect();
    assert_eq!(after.first(), Some(&"FS"), "{after:?}");
}

/// A console `$FE` taken but not written (its send deadline passed) claims only the first
/// reading after it: the controller stays asleep, and a local press later (button not
/// owned) is a local resume that ends the user pause (spec "Local resume ends a user
/// pause").
#[test]
fn local_resume_after_an_unsent_console_fe_ends_a_user_pause() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.button = FrontButton::Kept;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.command(Command::Pause).unwrap();
    assert_eq!(h.ctl.state, 0xFE);
    h.advance(MIN_OFF_MS + 1000);
    let id = 1000;
    let request = ConsoleRequest {
        id,
        command: ConsoleCommand::Enable,
        send_by_ms: h.now + CONSOLE_SEND_WINDOW_MS,
    };
    h.ch.console_submit(h.now, request).unwrap();
    // The link's reads go to the controller; the console frame is taken back unwritten.
    loop {
        let frame =
            h.ch.poll_transmit(h.now)
                .expect("the console `$FE` is picked");
        if h.ch.console_send_by().is_some() {
            assert!(frame.as_bytes().starts_with(b"$FE"));
            h.ch.console_not_sent(h.now);
            break;
        }
        for chunk in h.ctl.on_frame_chunks(h.now, frame.as_bytes()) {
            h.receive(&chunk);
        }
    }
    h.pump();
    let outcome = h.console_outcome(id).expect("ended");
    assert_eq!(outcome.result, ConsoleResult::Expired);
    assert!(h.console_sent.is_empty());
    h.advance(10_000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    let from = h.sent.len();
    let at = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0x03);
    h.inject(&at);
    h.advance(10_000);
    assert_eq!(h.count(from, "FS"), 0);
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// The console's claim on a wake ends with the first reading after its exchange: a console
/// `$FE` the controller refuses leaves it asleep, and a local press later (button not
/// owned) is still a local resume that ends the user pause (spec "Local resume ends a user
/// pause").
#[test]
fn local_resume_after_a_refused_console_fe_ends_a_user_pause() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.button = FrontButton::Kept;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.command(Command::Pause).unwrap();
    assert_eq!(h.ctl.state, 0xFE);
    h.advance(MIN_OFF_MS + 1000);
    h.ctl.override_next("FE", Override::Nk(""));
    let result = console_result(&mut h, "$FE");
    assert!(matches!(result, ConsoleResult::Nk(_)), "{result:?}");
    h.advance(10_000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    let from = h.sent.len();
    let at = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0x03);
    h.inject(&at);
    h.advance(10_000);
    assert_eq!(h.count(from, "FS"), 0);
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

fn bench() -> impl Strategy<Value = Bench> {
    let exchange = prop_oneof![
        3 => Just(Exchange::Answered),
        2 => Just(Exchange::ReplyLost),
        1 => Just(Exchange::LinkLost),
        1 => Just(Exchange::Reboot),
    ];
    (
        (any::<bool>(), any::<bool>(), 1u8..=3, exchange),
        (any::<bool>(), 0u64..30_000, any::<bool>(), 0u64..=30),
    )
        .prop_map(
            |(
                (button_live, asleep_at_start, awake_state, exchange),
                (readback_lost, extra_wait_ms, immediate_wake, gs_latency_ms),
            )| Bench {
                button_live,
                asleep_at_start,
                awake_state,
                exchange,
                readback_lost: readback_lost && exchange == Exchange::Answered,
                extra_wait_ms,
                immediate_wake,
                gs_latency_ms,
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Design D6 invariant: a console `$FE` never ends a user pause. Whatever the
    /// controller, its awake state, the exchange (answered, reply lost, link lost, `$AB`)
    /// and the read-back, the pause target stays and Nova sleeps the controller again.
    #[test]
    fn console_fe_never_ends_a_user_pause(b in bench()) {
        let (h, from, id, woke_ms) = console_fe_against_a_user_pause(b);
        assert_pause_restored(&h, b, from, id, woke_ms);
    }
}
