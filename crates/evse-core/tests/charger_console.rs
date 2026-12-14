//! Change `m1-debug-console` task 2.5: the debug console through the [`Charger`], which
//! hands the link its installer maximum, effective cap, reset latch and the end of its off
//! window on every turn (design D5), and keeps its own latches out of the console's frames
//! (D6). Oracles: the fake controller's ground truth and the frames written. L1.
//!
//! [`Charger`]: evse_core::charger::Charger
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{ChargerHarness, EXTERNAL};
use evse_core::charger::{Command, MIN_OFF_MS};
use evse_core::constraints::CapSource;
use link_support::FakeController;
use rapi::link::{ConsoleEffect, ConsoleRefused, ConsoleResult, Health, Start, TargetKind};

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
/// ago, so a console `$FE` is refused `too_soon` with about 50 s left (the window runs from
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
    assert!((50..=55).contains(&retry_after_s), "{retry_after_s} s");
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
            CapSource::Cable => continue,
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
