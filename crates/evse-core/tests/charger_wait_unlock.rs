//! The boot lock released during a pause (changes `m2-session-limits`, design D4b, and
//! `m4-unlock-every-pause`, D3): specs `charge-control`, "The boot lock does not outlast a pause" and
//! "What keeps the boot lock during a pause", and `solar-divert`, "Lock released at night". Every `$SB`
//! also meets the oracles of `charger_support::unlock` (INV9, I2). L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::{controller, option_on, House, Sun};
use charger_support::week::{at, night};
use charger_support::{by_nova, config, BY_USER};
use evse_core::charger::{
    ButtonAction, ChargeStatus, ChargerConfig, Command, EventKind, LimitValue, Mode, PauseCause,
    Rejected, RfidAccess, TapEffect, MIN_OFF_MS,
};
use evse_core::constraints::Gate;
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::State;
use link_support::{without_boot_notice, Cause, FrontButton, Override, Transition};
use rapi::link::{Health, TargetKind};

const NIGHT: Sun = Sun::Spare(-300);
const DAY: Sun = Sun::Spare(25_000);
const BY_GATE: ChargeStatus = by_nova(PauseCause::Gate);
/// From a boot to the release: the minimum off time, then the readings of a resync.
const UNLOCK_MS: u64 = MIN_OFF_MS + 15_000;

fn house(mode: Mode, sun: Sun) -> House {
    let mut ctl = controller();
    ctl.ev_flag = true;
    let cfg = ChargerConfig {
        installer_phases: 3,
        ..config()
    };
    let mut house = House::with(cfg, option_on(), mode, sun, ctl);
    house.start();
    house
}

/// Asleep since a session limit was reached, a minute ago.
fn stopped_by_the_limit() -> House {
    let mut house = house(Mode::Normal, DAY);
    house.run(60_000);
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(1_000)));
    house.run(240_000);
    assert_eq!(closed(&house), [Gate::SessionLimit]);
    assert_eq!(house.h.ctl.state, 0xFE);
    house
}

fn closed(house: &House) -> Vec<Gate> {
    house.h.ch.state(house.h.now).closed.iter().collect()
}

fn vehicle_connected(house: &House) -> Option<bool> {
    house.h.ch.state(house.h.now).vehicle_connected
}

fn unlocks(house: &House) -> usize {
    house.h.unlocks.len()
}

/// Asleep for `ms`, then the lock was released once, and by a `$SB` that woke nothing.
fn is_released(house: &mut House, ms: u64) {
    let (from, before) = (house.h.sent.len(), unlocks(house));
    house.stays_asleep(ms);
    assert_eq!(unlocks(house), before + 1);
    assert_eq!(house.h.count(from, "SB"), 1);
    assert!(!house.h.ctl.boot_locked);
}

/// The lock is still there after `ms`, and no `$SB` was sent.
fn stays_locked(house: &mut House, ms: u64) {
    let from = house.h.sent.len();
    house.stays_asleep(ms);
    assert_eq!(house.h.count(from, "SB"), 0, "{:?}", closed(house));
    assert!(house.h.ctl.boot_locked);
}

fn press(house: &mut House) -> ButtonAction {
    let from = house.h.events.len();
    house.press();
    let mut actions = house.h.events[from..].iter().filter_map(|e| match e.kind {
        EventKind::Button { action, .. } => Some(action),
        _ => None,
    });
    actions.next().expect("no button event")
}

// ---- The boot lock does not outlast a pause -----------------------------------------------------

/// The controller alone, then Nova too.
#[test]
fn scenario_power_cut_with_a_limit_reached() {
    for (nova_too, there) in [(false, true), (false, false), (true, true), (true, false)] {
        let mut house = stopped_by_the_limit();
        let from = house.h.sent.len();
        house.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
        if nova_too {
            house.power_cut(3_600_000, 0, 0);
        } else {
            house.reboot();
        }
        let on = house.h.now;
        is_released(&mut house, if nova_too { UNLOCK_MS } else { 20_000 });
        let sb = house.h.index_of(from, "SB").unwrap();
        assert!(house.h.index_of(from, "FS").unwrap() < sb);
        assert!(!nova_too || house.h.sent[sb].at_ms >= on + MIN_OFF_MS);
        assert_eq!(vehicle_connected(&house), Some(there));
        let limit = house.h.ch.session_limit();
        assert_eq!(limit.is_some_and(|v| v.limit.reached), there);
    }
}

#[test]
fn a_reboot_out_of_a_charge_waits_for_the_minimum_off_time() {
    let mut house = house(Mode::Solar, DAY);
    house.run(180_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    let from = house.h.sent.len();
    house.sun(NIGHT);
    house.reboot();
    let rebooted = house.h.now;
    is_released(&mut house, UNLOCK_MS);
    let sb = house.h.index_of(from, "SB").unwrap();
    assert!(house.h.sent[sb].at_ms >= rebooted + MIN_OFF_MS);
}

/// The gates behind which Nova does not know what it would release, or is about to restart.
#[test]
fn scenario_gate_that_keeps_the_lock() {
    type Close = fn(&mut House, bool);
    let gates: [(Gate, Close); 5] = [
        (Gate::InstallerConfigInvalid, |house, closed| {
            house.gate(closed)
        }),
        (Gate::FirmwareUpdate, |house, closed| {
            house.h.hold_for_update(u32::from(closed));
        }),
        // `$GS` alone gets no answer: the link stays up.
        (Gate::ControllerFault, |house, closed| {
            house.h.ctl.clear_overrides();
            for _ in 0..200 * usize::from(closed) {
                house.h.ctl.override_next("GS", Override::Mute);
            }
        }),
        (Gate::HeartbeatUnavailable, |house, closed| {
            house.h.ctl.heartbeat_supported = !closed;
            house.link_flap();
        }),
        (Gate::UnsupportedController, |house, closed| {
            house.h.ctl.absent = if closed { vec!["GS"] } else { Vec::new() };
            house.reboot();
        }),
    ];
    for (gate, close) in gates {
        let mut house = stopped_by_the_limit();
        house.reboot();
        close(&mut house, true);
        stays_locked(&mut house, 300_000);
        let gates = closed(&house);
        assert!(gates.contains(&gate), "{gate:?}: {gates:?}");
        assert!(gates.contains(&Gate::SessionLimit), "{gate:?}: {gates:?}");
        // The link may keep the lock too: the request itself. It takes none from an unsupported
        // controller.
        if house.h.health() == Health::Up {
            assert_eq!(house.h.target(), Some(TargetKind::Pause), "{gate:?}");
        } else {
            assert_eq!(gate, Gate::UnsupportedController);
        }
        close(&mut house, false);
        house.stays_asleep(60_000);
        assert_eq!(unlocks(&house), 1, "{gate:?}");
        assert_eq!(closed(&house), [Gate::SessionLimit]);
    }
}

/// Awake at its boot, in the window of its timer: unlocked, it would wake each second.
#[test]
fn scenario_delay_timer_enabled_on_the_controller() {
    let mut house = stopped_by_the_limit();
    house.h.ctl.delay_timer_window = true;
    let from = house.h.sent.len();
    house.reboot();
    house.run(600_000);
    let transitions = house.h.ctl.transitions.iter();
    let woken = transitions.filter(|t| t.cause == Cause::DelayTimer).count();
    assert_eq!(woken, 0);
    assert_eq!(house.h.ctl.state, 0xFE);
    assert!(house.h.ctl.boot_locked && house.h.count(from, "FS") > 0);
    assert_eq!(house.h.status(), BY_GATE);
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 60_000);
}

/// The release becomes due, by the end of the off time or by the last other gate that opens, that
/// long after a reset which Nova cannot see: the `$SB` would start a charge at the end of that boot.
#[test]
fn an_unseen_reset_before_the_release_is_due_gets_no_release() {
    let race = |mut house: House, due_ms: u64, open: fn(&mut House)| {
        assert_eq!((unlocks(&house), house.h.ctl.state), (0, 0xFE));
        house.h.ctl.power_on(house.h.now);
        house.stays_asleep(due_ms);
        open(&mut house);
        house.stays_asleep(8_000);
        let waiting = house.h.ctl.buffered();
        assert!(!waiting.is_empty(), "nothing was sent meanwhile");
        assert!(!waiting.contains(&"SB".to_string()), "{waiting:?}");
        let boot = house.h.ctl.finish_boot(house.h.now, false);
        house.h.inject(&without_boot_notice(&boot));
        is_released(&mut house, UNLOCK_MS);
    };
    for due_ms in (200..5_000).step_by(300) {
        let mut house = stopped_by_the_limit();
        house.power_cut(3_600_000, 0, 0);
        house.stays_asleep(MIN_OFF_MS - due_ms);
        race(house, due_ms, |_| {});

        // At any moment of the periods of the polls and of the heartbeat.
        for phase_ms in (0..15_000).step_by(700) {
            let mut house = stopped_by_the_limit();
            house.h.hold_for_update(1);
            house.reboot();
            house.stays_asleep(60_000 + phase_ms);
            race(house, due_ms, |house| {
                house.h.hold_for_update(0);
            });
        }
    }
}

/// The outcome of the unlock is not read: it may have reached a controller that was booting, and
/// started a charge. A reboot before the next reading starts the off time again.
#[test]
fn a_reboot_after_an_unanswered_release_starts_the_off_time_again() {
    let mut house = stopped_by_the_limit();
    house.reboot();
    let before = unlocks(&house);
    house.h.ctl.at_events = false;
    house.h.ctl.override_next("SB", Override::ReplyLost);
    while unlocks(&house) == before {
        house.run(1);
    }
    house.reboot();
    let answer = house.h.command(Command::Resume);
    assert!(
        matches!(answer, Err(Rejected::TooSoon { .. })),
        "{answer:?}"
    );
    house.stays_asleep(MIN_OFF_MS);
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 10_000);
}

/// The delay timer sleeps right after the boot: before Nova's start, or on top of Nova's own pause. The
/// lock goes, the user pause stays.
#[test]
fn an_unexplained_stop_under_the_lock_is_released() {
    let before_nova = |mode| {
        let mut ctl = controller();
        let _unread = ctl.boot(0, true);
        let mut house = House::with(config(), option_on(), mode, NIGHT, ctl);
        house.start();
        house
    };
    let in_a_pause = |mode| {
        let mut house = stopped_by_the_limit();
        house.command(Command::SetMode(mode));
        house.sun(NIGHT);
        house.run(60_000);
        assert_eq!(house.h.status(), BY_GATE);
        let at = house.h.ctl.boot(house.h.now, true);
        house.h.inject(&at);
        house
    };
    for mode in [Mode::Normal, Mode::Solar] {
        for mut house in [before_nova(mode), in_a_pause(mode)] {
            is_released(&mut house, 600_000);
            assert_eq!(house.h.status(), BY_USER);
            let from = house.h.sent.len();
            house.sun(DAY);
            house.stays_asleep(300_000);
            house.command(Command::Resume);
            house.run(60_000);
            assert_eq!(house.h.count(from, "FE"), 1);
        }
    }
}

#[test]
fn scenario_off_or_user_pause_under_the_lock() {
    for (cmd, cause) in [
        (Command::Pause, PauseCause::UserPause),
        (Command::SetMode(Mode::Off), PauseCause::ModeOff),
    ] {
        for (mode, there) in [(Mode::Normal, true), (Mode::Solar, false)] {
            let mut house = house(mode, DAY);
            house.run(180_000);
            house.command(cmd);
            house.run(MIN_OFF_MS);
            let from = house.h.sent.len();
            house.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
            house.reboot();
            is_released(&mut house, 20_000);
            assert!(house.h.index_of(from, "FS").unwrap() < house.h.index_of(from, "SB").unwrap());
            house.stays_asleep(600_000);
            assert_eq!(house.h.status(), by_nova(cause));
            assert_eq!(vehicle_connected(&house), Some(there));
        }
    }
}

/// The request was in force: the reboot is known, the sleep not read yet.
#[test]
fn scenario_pause_right_before_the_release() {
    for (cmd, cause) in [
        (Command::Pause, PauseCause::UserPause),
        (Command::SetMode(Mode::Off), PauseCause::ModeOff),
    ] {
        let mut house = stopped_by_the_limit();
        let at = house.h.ctl.boot(house.h.now, false);
        house.h.receive(&at);
        while house.h.ctl.state != 0xFE {
            assert!(house.h.step(), "no $FS");
        }
        assert!(house.h.ctl.boot_locked);
        assert_eq!(house.h.target(), Some(TargetKind::PauseUnlock));
        house.command(cmd);
        is_released(&mut house, 20_000);
        house.stays_asleep(600_000);
        assert_eq!(house.h.status(), by_nova(cause));
        assert!(closed(&house).contains(&Gate::SessionLimit));
    }
}

/// A press may have put it to sleep: Nova cannot tell (as for a hand-over). Power returns before a slot.
#[test]
fn scenario_button_present_and_not_owned_during_a_pause() {
    for mode in [Mode::Solar, Mode::Scheduled] {
        let mut ctl = controller();
        ctl.button = FrontButton::Kept;
        let mut house = House::with_schedule(ctl, mode, night(), NIGHT, Some(at(0, 12, 0)));
        house.run(120_000);
        assert_eq!(house.h.status(), BY_GATE);
        assert!(!house.h.ch.state(house.h.now).button_owned);
        house.reboot();
        stays_locked(&mut house, 600_000);
    }
}

#[test]
fn scenario_controller_that_wakes_after_the_release() {
    for state in [0x02, 0x03] {
        let mut house = stopped_by_the_limit();
        house.reboot();
        is_released(&mut house, 20_000);
        house.h.ctl.awake_state = state;
        let from = house.h.sent.len();
        let at = house.h.ctl.wake_by_itself(house.h.now);
        assert_eq!(house.h.ctl.state, state);
        let woken = house.h.now;
        house.h.inject(&at);
        house.run(1_000);
        let fs = house.h.index_of(from, "FS").expect("no $FS");
        assert!(house.h.sent[fs].at_ms <= woken + 1_000);
        house.stays_asleep(600_000);
        assert_eq!(closed(&house), [Gate::SessionLimit]);
    }
}

/// Accepted (D4b, "Left over"): the controller resets unseen between the reading and the `$SB`, which
/// then starts a charge, at the 6 A of the reboot before: a pause raises no current that it knows (spec
/// `rapi-link`, "The current is set again right before a start"). It ends at the first reading that
/// shows it.
#[test]
fn scenario_unseen_reset_release_under_a_pause() {
    let at_night = || {
        let mut house = house(Mode::Solar, NIGHT);
        house.run(120_000);
        house
    };
    let waits: [(fn() -> House, Gate); 2] = [
        (stopped_by_the_limit, Gate::SessionLimit),
        (at_night, Gate::BelowMinimum),
    ];
    for (wait, gate) in waits {
        for (at_events, reset_ms) in [(true, 0), (true, 900), (false, 0), (false, 900)] {
            let mut house = wait();
            house.command(Command::SetPermanentLimit { limit_ma: 10_000 });
            house.h.hold_for_update(1);
            house.reboot();
            house.stays_asleep(60_000);
            house.h.ctl.at_events = at_events;
            let from = house.h.sent.len();
            while house.h.count(from, "GS") == 0 {
                house.run(1);
            }
            house.run(reset_ms);
            let _unseen = house.h.ctl.boot(house.h.now, false);
            assert_eq!(house.h.ctl.capacity_a, 32);
            let (from, crossed) = (house.h.sent.len(), house.h.now);
            house.h.hold_for_update(0);
            assert_eq!(house.h.count(from, "SB"), 1);
            assert!(house.h.crossed_a_reset);
            let charge = |t: &Transition| t.at_ms == crossed && t.to == 0x03;
            assert!(house.h.ctl.transitions.iter().any(charge), "no charge");
            assert_eq!(house.h.ctl.capacity_a, 6);

            // `$AT 03` in that ms, else the resync that the next `$GG` starts.
            while house.h.count(from, "FS") == 0 {
                let read = house.h.ch.link().snapshot().state;
                assert!(read.is_none_or(|s| s.value != 0x03), "read, but no $FS");
                assert!(house.h.now < crossed + 1_000, "still charging");
                house.run(1);
            }
            house.run(1);
            house.stays_asleep(600_000);
            assert_eq!(house.h.count(from, "FE"), 0);
            assert_eq!(closed(&house), [gate]);
            // Asleep again before Nova sees the boot: read as an unexplained stop (design, S4b).
            let by = if at_events { BY_USER } else { BY_GATE };
            assert_eq!(house.h.status(), by);
        }
    }
}

/// A user pause that a press ended at night, on a controller that rebooted since.
fn resumed_at_night_then_released() -> House {
    let mut house = house(Mode::Solar, NIGHT);
    house.run(120_000);
    house.command(Command::Pause);
    // The timer of the controller delays the release until after the press.
    house.h.ctl.delay_timer_window = true;
    house.reboot();
    stays_locked(&mut house, 120_000);
    assert_eq!(house.h.status(), BY_USER);
    let from = unlocks(&house);
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    house.h.ctl.delay_timer_window = false;
    house.stays_asleep(30_000);
    assert_eq!(unlocks(&house), from + 1);
    assert_eq!(house.h.status(), BY_GATE);
    house
}

#[test]
fn scenario_second_press_after_the_release() {
    let mut house = resumed_at_night_then_released();
    assert_eq!(press(&mut house), ButtonAction::Paused);
    assert_eq!(house.h.status(), BY_USER);
    house.sun(DAY);
    house.stays_asleep(600_000);
    assert_eq!(house.h.status(), BY_USER);
}

#[test]
fn a_factory_reset_after_the_release_takes_the_resume_back() {
    let mut house = resumed_at_night_then_released();
    let events = house.h.events.len();
    house.h.hold_local_resume(true);
    assert!(house.h.events[events..].iter().any(|e| matches!(
        e.kind,
        EventKind::Button {
            action: ButtonAction::ResumeCancelled,
            ..
        }
    )));
    assert_eq!(house.h.status(), BY_USER);
    assert!(house.h.user_pause_truth().is_some());
    house.sun(DAY);
    house.stays_asleep(600_000);
}

// ---- solar-divert -------------------------------------------------------------------------------

#[test]
fn scenario_lock_released_at_night() {
    let mut house = house(Mode::Solar, NIGHT);
    house.run(120_000);
    let before = unlocks(&house);
    house.reboot();
    house.run_with(120_000, |house| {
        assert_eq!((house.cap(), house.state()), (0, State::Waiting));
    });
    assert_eq!(unlocks(&house), before + 1);
    // The morning needs no `$SB` any more.
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, 110_000);
    assert_eq!(house.h.count(from, "SB"), 0);
}

/// The reading that proves the surplus is taken in the turn right after the `$SB`. A start in
/// progress would lose that proof at the next reading of the sleeping controller.
#[test]
fn the_release_puts_no_start_in_progress() {
    let mut house = house(Mode::Solar, NIGHT);
    house.run(120_000);
    house.sun(DAY);
    house.run(55_000);
    house.sun = Sun::Silent;
    house.run(15_000);
    assert_eq!(house.cap(), 0);
    let at = house.h.ctl.boot(house.h.now, false);
    house.h.receive(&at);
    let answer = loop {
        match house.h.send_one() {
            Some(answer) if unlocks(&house) == 1 => break answer,
            Some(answer) => answer.iter().for_each(|line| house.h.receive(line)),
            None => {
                house.h.jump(100);
                house.h.ch.handle_tick(house.h.now);
            }
        }
    };
    let (from, opened) = (house.h.sent.len(), house.h.now);
    house.sun = DAY;
    house.reading();
    answer.iter().for_each(|line| house.h.receive(line));
    house.run_with(29_000, |house| assert!(house.cap() > 0));
    house.starts_once(from, 5_000);
    assert!(house.first_wake(from).unwrap() >= opened + 30_000);
}

/// "Cloud while the current is being set" and "Reading lost while the current is being set", on a
/// controller that rebooted into its lock in steady sun: the dwell runs, every gate is open.
#[test]
fn a_cloud_while_the_current_is_being_set_under_the_lock() {
    for lost in [NIGHT, Sun::Bad] {
        let mut house = house(Mode::Solar, NIGHT);
        house.run(120_000);
        house.sun(DAY);
        while !closed(&house).is_empty() {
            house.run(500);
        }
        // The dwell over, the current refused, then sent with no answer yet: the start waits for it.
        for _ in 0..200 {
            house.h.ctl.override_next("SC", Override::Nk(""));
        }
        let from = house.h.sent.len();
        house.reboot();
        house.run(120_000);
        assert!(closed(&house).is_empty());
        assert!(house.h.ctl.boot_locked);
        assert_eq!(house.h.count(from, "SB"), 0);
        let from = house.h.sent.len();
        house.h.ctl.clear_overrides();
        house.h.ctl.override_next("SC", Override::Mute);
        while house.h.count(from, "SC 32 V") == 0 {
            house.run(10);
        }
        house.sun(lost);
        assert_eq!(closed(&house), [Gate::BelowMinimum]);
        assert_eq!((house.h.count(from, "SC 32 V"), house.wakes(from)), (1, 0));
        assert_eq!(house.h.count(from, "SB"), 0);
        is_released(&mut house, 60_000);
        assert_eq!(house.h.status(), BY_GATE);
    }
}

#[test]
fn a_limit_reached_at_night_waits_for_both() {
    let mut house = stopped_by_the_limit();
    house.command(Command::SetMode(Mode::Solar));
    house.sun(NIGHT);
    house.run(120_000);
    assert_eq!(closed(&house), [Gate::BelowMinimum, Gate::SessionLimit]);
    house.reboot();
    is_released(&mut house, 20_000);
    house.sun(DAY);
    house.stays_asleep(300_000);
    assert_eq!(closed(&house), [Gate::SessionLimit]);
}

// ---- A missing badge (change `m4-rfid`, design D4) ----------------------------------------------

/// The power returns: the lock is released on a sleeping controller, which shows the car, and
/// nobody gets a permission from it.
#[test]
fn a_missing_badge_releases_the_lock_after_a_power_cut() {
    for there in [true, false] {
        let mut house = house(Mode::Normal, DAY);
        house.h.set_access(true, false);
        house.run(60_000);
        let from = house.h.sent.len();
        house.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
        house.power_cut(3_600_000, 0, 0);
        is_released(&mut house, UNLOCK_MS);
        let sb = house.h.index_of(from, "SB").unwrap();
        assert!(house.h.index_of(from, "FS").unwrap() < sb);
        assert_eq!(closed(&house), [Gate::Rfid]);
        assert_eq!(house.h.access(), RfidAccess::Waiting);
        assert_eq!(vehicle_connected(&house), Some(there));
        house.stays_asleep(600_000);
        // The lock is gone: the badge needs only a `$FE`.
        if there {
            let from = house.h.sent.len();
            assert_eq!(house.h.tap(3), TapEffect::Started);
            house.starts_once(from, 1_000);
            assert_eq!(house.h.count(from, "SB"), 0);
        }
    }
}

#[test]
fn a_missing_badge_and_the_lack_of_sun_release_the_lock() {
    let mut house = house(Mode::Solar, NIGHT);
    house.h.set_access(true, false);
    house.run(120_000);
    assert_eq!(closed(&house), [Gate::BelowMinimum, Gate::Rfid]);
    house.reboot();
    is_released(&mut house, UNLOCK_MS);
    house.sun(DAY);
    house.stays_asleep(300_000);
}

/// The wattage is short at the reboot, with a badge missing or not.
#[test]
fn scenario_load_shedding_under_the_lock() {
    for badge_missing in [false, true] {
        let mut house = house(Mode::Normal, DAY);
        house.h.set_access(badge_missing, false);
        house.run(60_000);
        *house.shedding() = Shedding {
            enabled: true,
            power_limit_w: 6_000,
            rise_filter_s: 0,
            ..Shedding::DISABLED
        };
        house.sun(Sun::Spare(-5_000));
        house.run(MIN_OFF_MS);
        let from = house.h.sent.len();
        house.reboot();
        is_released(&mut house, 20_000);
        assert!(house.h.index_of(from, "FS").unwrap() < house.h.index_of(from, "SB").unwrap());
        house.stays_asleep(300_000);
        assert!(closed(&house).contains(&Gate::BelowMinimum));
        // It is Nova's own pause: the power back, only a missing badge holds it.
        let from = house.h.sent.len();
        house.sun(DAY);
        house.shedding().power_limit_w = 60_000;
        if badge_missing {
            house.stays_asleep(60_000);
            assert_eq!(closed(&house), [Gate::Rfid]);
        } else {
            house.starts_once(from, 60_000);
        }
    }
}
