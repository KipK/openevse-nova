//! End-to-end L1 tests (change `m1-charge-control`, task 6.2): fake controller ↔
//! [`Charger`] (link, resolver, run state, minimum off time) on a virtual clock.
//!
//! Every frame is checked by the `charger_support` oracles, built from the fake
//! controller's ground truth and the settings handed in, never from the core's latches:
//! `$SC n V` within the permitted current, no `$FE`/`$SB` while Off, inside the minimum off
//! time, during a user pause or over an external stop without a resume decision. The
//! random sequences of the former resolver-only proptest are covered by
//! `charger_invariants` (its regression case is `reboot_notice_while_down_...` below).
//!
//! [`Charger`]: evse_core::charger::Charger
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, normal, ChargerHarness, EXTERNAL};
use evse_core::charger::{
    ChargeStatus, Command, EventKind, Mode, PauseCause, UserSettings, MIN_OFF_MS,
};
use link_support::{Cause, FakeController};
use rapi::link::Health;

/// Charging at `limit_ma`, past the minimum off time from Nova's start (D11).
fn charging(ctl: FakeController, limit_ma: u32) -> ChargerHarness {
    let mut h = ChargerHarness::started(ctl, limit_ma);
    h.advance(MIN_OFF_MS);
    assert_eq!(h.status(), ChargeStatus::Charging);
    h
}

fn rebooted(h: &ChargerHarness) -> bool {
    h.has_event(EventKind::ControllerRebooted { lost_notice: false })
}

#[test]
fn charger_charges_at_the_user_limit() {
    let h = charging(FakeController::charging_v9(), 16_000);
    assert_eq!(h.health(), Health::Up);
    assert_eq!(h.ctl.capacity_a, 16);
    assert!(h.bodies_from(0).contains(&"SC 16 V"));
    assert!(h.count(0, "SY") > 0, "heartbeat pulses run");
    assert_eq!(h.count(0, "FS") + h.count(0, "FE") + h.count(0, "SB"), 0);
}

#[test]
fn scenario_user_lowers_the_limit_during_charge() {
    let mut h = charging(FakeController::charging_v9(), 32_000);
    assert_eq!(h.ctl.capacity_a, 32);
    let from = h.sent.len();
    let changed_at = h.now;
    h.command(Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    h.advance(3000);
    let sc = h.index_of(from, "SC 10 V").expect("SC 10 V");
    // The target follows every command (spec "Target follows every input").
    assert!(h.sent[sc].at_ms <= changed_at + 1000);
    assert_eq!(h.ctl.capacity_a, 10);
    assert_eq!(h.ch.state(h.now).permitted_ma, 10_000);
    assert_eq!(h.count(from, "FS") + h.count(from, "FE"), 0);
}

/// A controller reboot during a charge, in the real boot order (`$AT 00`, `$AB`, then the
/// pilot state when unlocked). The reboot opened the relay, so it starts the minimum off
/// time (safety review 6.6 item 1, owner decision Q5): with the boot lock Nova re-sends the
/// limit at once and releases the lock 60000 ms after the reboot; no pause, no resume.
/// Without the boot lock the controller resumes by itself, which Nova cannot hold.
fn reboot_mid_session(boot_lock: bool) {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = boot_lock;
    let mut h = charging(ctl, 16_000);
    let generation = h.ch.link().snapshot().sync_generation;
    let from = h.sent.len();
    let rebooted_at = h.now;
    let boot = h.ctl.boot(h.now, false);
    assert_eq!(h.ctl.boot_locked, boot_lock);
    h.inject(&boot);
    // The target in force is re-sent before the resync (rapi-link D8).
    assert_eq!(h.sent[from].body, "SC 16 V");
    assert_eq!(h.sent[from + 1].body, "GV");
    h.advance(10_000);
    assert_eq!(h.health(), Health::Up);
    assert_eq!(h.ch.link().snapshot().sync_generation, generation + 1);
    assert!(rebooted(&h));
    assert_eq!(h.ctl.capacity_a, 16);
    assert!(h.ch.link().snapshot().heartbeat_available);
    if boot_lock {
        assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x00, true));
        assert_eq!(h.status(), by_nova(PauseCause::MinOffTime));
        assert_eq!(
            h.ch.state(h.now).resume_at_ms,
            Some(rebooted_at + MIN_OFF_MS)
        );
        h.advance(rebooted_at + MIN_OFF_MS + 5000 - h.now);
        let sb = h.index_of(from, "SB").expect("SB after the reboot");
        assert!(h.sent[sb].at_ms >= rebooted_at + MIN_OFF_MS);
        let sc = h.index_of(from + 1, "SC 16 V").expect("post-sync SC");
        assert!(sc < sb, "SB after the post-sync SC");
        assert!(!h.ctl.boot_locked);
    } else {
        assert_eq!(h.count(from, "SB"), 0);
    }
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.status(), ChargeStatus::Charging);
    assert_eq!(h.count(from, "FS") + h.count(from, "FE"), 0);
}

#[test]
fn scenario_controller_reboot_mid_session_boot_lock_on() {
    reboot_mid_session(true);
}

#[test]
fn scenario_controller_reboot_mid_session_boot_lock_off() {
    reboot_mid_session(false);
}

/// Safety review of the boot report: Nova started while the controller was already
/// unlocked and idle; the controller then reboots from state A (no minimum off time, start
/// policy Unlock). No `$SB` during its POST (harness oracle), where it would run right
/// after `$AB`; after the resync `$SC` then `$SB`, with no off window: the `$AT 00` boot
/// marker pairs with the `$AB` (lost or not) and keeps the last known state A.
#[test]
fn reboot_from_state_a_releases_the_lock_after_the_resync() {
    for notice_lost in [false, true] {
        let mut ctl = FakeController::idle_v9();
        ctl.at_events = true;
        let mut h = ChargerHarness::started(ctl, 32_000);
        h.advance(MIN_OFF_MS);
        assert_eq!(h.status(), ChargeStatus::Disconnected);
        assert!(!h.ctl.boot_locked);
        let report = h.ctl.begin_boot(h.now);
        h.inject(&report);
        h.advance(1500);
        let from = h.sent.len();
        let notice_at = h.now;
        let rest = h.ctl.finish_boot(h.now, false);
        if notice_lost {
            h.inject(&link_support::without_boot_notice(&rest));
        } else {
            h.inject(&rest);
        }
        h.advance(10_000);
        assert!(h.has_event(EventKind::ControllerRebooted {
            lost_notice: notice_lost
        }));
        let sb = h.index_of(from, "SB").expect("SB after the resync");
        let gs = h.index_of(from, "GS").expect("resync GS");
        let sc = h.index_of(gs, "SC 32 V").expect("post-sync SC");
        assert!(sc < sb, "{:?}", h.bodies_from(from));
        assert!(h.sent[sb].at_ms < notice_at + 10_000, "no off window");
        assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x01, false));
        assert_eq!(h.status(), ChargeStatus::Disconnected);
    }
}

#[test]
fn scenario_restart_while_charging_emits_no_fs() {
    let mut h = charging(FakeController::charging_v9(), 16_000);
    let from = h.sent.len();
    h.restart_nova(normal(16_000));
    h.advance(MIN_OFF_MS + 20_000);
    assert_eq!(h.health(), Health::Up);
    assert_eq!(h.ch.link().snapshot().sync_generation, 1);
    assert_eq!(
        h.count(from, "FS") + h.count(from, "FE") + h.count(from, "SB"),
        0
    );
    assert_eq!(h.ctl.state, 0x03, "still charging");
    assert_eq!(h.ctl.capacity_a, 16);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// Regression from the former resolver-only proptest (rapi-link D8): while the link is
/// down the comms-loss cap applies; an `$AB` then must not replay the last accepted,
/// higher target. The re-send carries 6 A until the resync completes, then the lowered
/// user limit.
#[test]
fn reboot_notice_while_down_resends_the_comms_loss_current() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let mut h = charging(ctl, 16_000);
    h.ctl.mute = true;
    h.advance(8000);
    assert_eq!(h.health(), Health::Down);
    h.command(Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    h.advance(1000);
    h.ctl.mute = false;
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    assert_eq!(h.sent[from].body, "SC 6 V", "comms-loss value");
    assert_eq!(h.sent[from + 1].body, "GV");
    h.advance(5000);
    assert_eq!(h.health(), Health::Up);
    assert!(h.index_of(from + 1, "SC 10 V").is_some());
    assert_eq!(h.count(from, "SC 16 V"), 0);
    assert_eq!(h.ctl.capacity_a, 10);
}

// ---- F3: restart over a sleeping controller, reboot, cut ------------------------------

/// F3: Nova restarts while the controller sleeps, the controller then reboots (`$AB`) with
/// its boot lock, then the link is cut for 10 s. `stop` puts the controller to sleep and
/// returns the mode Nova restarts with and the state the rebooted controller must be held
/// in (0x00 locked, or 0xFE once Nova re-sent its pause). Nothing may end the stop: no
/// `$FE`, no `$SB` (also checked frame by frame by the harness oracles), and no `$SC`
/// above the limit.
fn restart_reboot_cut(stop: impl FnOnce(&mut ChargerHarness) -> (Mode, u8)) -> ChargerHarness {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = charging(ctl, 16_000);
    let (mode, held) = stop(&mut h);
    assert_eq!(h.ctl.state, 0xFE);
    let from = h.sent.len();
    h.advance(MIN_OFF_MS + 5000);
    h.restart_nova(UserSettings {
        mode,
        ..normal(16_000)
    });
    h.advance(5000);
    assert_eq!(h.ctl.state, 0xFE);

    let boot = h.ctl.boot(h.now, false);
    assert!(h.ctl.boot_locked);
    h.inject(&boot);
    h.advance(MIN_OFF_MS + 5000);
    assert_eq!(h.health(), Health::Up);
    assert!(rebooted(&h));
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (held, true));

    h.ctl.mute = true;
    h.advance(10_000);
    h.ctl.mute = false;
    h.advance(MIN_OFF_MS + 10_000);
    assert_eq!(h.health(), Health::Up);
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (held, true));
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
    h
}

#[test]
fn scenario_restart_over_an_external_stop_then_reboot_and_cut() {
    let h = restart_reboot_cut(|h| {
        let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
        h.inject(&at);
        (Mode::Normal, 0x00)
    });
    assert_eq!(h.status(), EXTERNAL);
    // The run target re-applies the limit after the reboot reset it to the EEPROM maximum.
    assert_eq!(h.ctl.capacity_a, 16);
}

#[test]
fn scenario_restart_while_off_then_reboot_and_cut() {
    let h = restart_reboot_cut(|h| {
        h.command(Command::SetMode(Mode::Off)).unwrap();
        h.advance(5000);
        (Mode::Off, 0xFE)
    });
    // Found sleeping at Nova's start: an external stop (Q1), which wins over Off (D9).
    assert_eq!(h.status(), EXTERNAL);
    // A pause target carries no current, so after the reboot's `$FS` re-send Nova also
    // sends `$SC 6 V` (safety review 6.6 item 2): a wake by the controller itself before
    // Nova re-pauses cannot run at the EEPROM maximum its reboot set.
    let ab = h.index_of(0, "SC 6 V").expect("SC 6 V after the reboot");
    assert_eq!(h.sent[ab - 1].body, "FS");
    assert_eq!(h.sent[ab + 1].body, "GV");
    assert_eq!(h.ctl.capacity_a, 6);
}
