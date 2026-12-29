//! The scenarios of the `charge-control` requirements that `m2-solar-divert` changes, in mode
//! Normal and in mode Solar under a steady sun (task 3.5), and in mode Scheduled (change
//! `m2-schedule-boost`, task 3.3): in a slot, and outside the slots under the same sun. Where the sun
//! decides a start needs 60 s of it too, so only the latest time of a wake differs.
//!
//! Every scenario holds in the four cases, but those of mode Off, where nothing charges, which are
//! told once. Mode Scheduled outside the slots without the sun charges nothing either: its waits are
//! in `charger_schedule`.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::{controller, option_on, House, Sun};
use charger_support::week::{at, night, or_sun, schedule, slot};
use charger_support::{by_nova, config, EXTERNAL};
use evse_core::charger::{
    ButtonAction, ChargeStatus, Command, EventKind, Mode, PauseCause, Rejected, Warning, MIN_OFF_MS,
};
use evse_core::constraints::{Gate, Gates};
use link_support::{Cause, FakeController, FrontButton, Override};

const SUNNY: Sun = Sun::Spare(4_000);
const DWELL_MS: u64 = 30_000;
/// The longest wait for a steady sun, then the dwell.
const SUN_MS: u64 = 66_000 + DWELL_MS;

/// The mode, and who decides in it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Normal,
    Solar,
    /// Mode Scheduled in a slot that never ends.
    InASlot,
    /// Mode Scheduled with the sun option, hours from its slot.
    OutsideTheSlots,
}

impl Case {
    fn mode(self) -> Mode {
        match self {
            Case::Normal => Mode::Normal,
            Case::Solar => Mode::Solar,
            Case::InASlot | Case::OutsideTheSlots => Mode::Scheduled,
        }
    }

    fn by_the_sun(self) -> bool {
        matches!(self, Case::Solar | Case::OutsideTheSlots)
    }

    /// Not started. The schedule is there in every mode, and the time is known.
    fn house(self, ctl: FakeController) -> House {
        let mut house = House::with(config(), option_on(), self.mode(), SUNNY, ctl);
        house.period_ms = 5_000;
        house.h.schedule = match self {
            Case::OutsideTheSlots => or_sun(night()),
            _ => schedule(&[slot((0, 0), (0, 0))]),
        };
        house.h.hand_over_grid();
        house.h.set_wall_clock(at(0, 8, 0));
        house
    }
}

fn each(test: impl Fn(Case)) {
    test(Case::Normal);
    test(Case::Solar);
    test(Case::InASlot);
    test(Case::OutsideTheSlots);
}

fn with(mode: Case, ctl: FakeController) -> House {
    let mut house = mode.house(ctl);
    house.start();
    house.run(180_000);
    house
}

fn charging(mode: Case) -> House {
    let house = with(mode, controller());
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    house
}

/// The button stays the controller's.
fn local_button(mode: Case) -> House {
    let mut ctl = controller();
    ctl.button = FrontButton::Kept;
    with(mode, ctl)
}

/// Asleep by itself since long enough for a resume, in the sun.
fn stopped(mode: Case) -> House {
    let mut house = charging(mode);
    house.stop_by_itself();
    house.stays_asleep(120_000);
    assert_eq!(house.h.status(), EXTERNAL);
    house
}

fn button_action(house: &House, from: usize) -> ButtonAction {
    let mut actions = house.h.events[from..].iter().filter_map(|e| match e.kind {
        EventKind::Button { action, .. } => Some(action),
        _ => None,
    });
    let action = actions.next().expect("no button event");
    assert_eq!(actions.next(), None);
    action
}

// ---- Explicit pause and resume commands ------------------------------------------------------

#[test]
fn scenario_user_pause() {
    each(|mode| {
        let mut house = charging(mode);
        let from = house.h.sent.len();
        house.command(Command::Pause);
        assert_eq!(house.h.control_frames_from(from).first(), Some(&"FS"));
        assert_eq!(house.h.status(), by_nova(PauseCause::UserPause));
        house.stays_asleep(300_000);
        assert_eq!(house.h.status(), by_nova(PauseCause::UserPause));
    });
}

#[test]
fn scenario_user_resumes_an_external_stop() {
    each(|mode| {
        let mut house = stopped(mode);
        let from = house.h.sent.len();
        house.command(Command::Resume);
        assert_eq!(house.wakes(from), 1, "at once: the sun was steady");
        house.starts_once(from, 0);
    });
}

#[test]
fn scenario_resume_with_a_closed_gate() {
    each(|mode| {
        let mut house = charging(mode);
        house.command(Command::Pause);
        house.gate(true);
        house.run(60_000);
        let from = house.h.sent.len();
        let mut closed = Gates::NONE;
        closed.insert(Gate::InstallerConfigInvalid);
        let refused = house.h.command(Command::Resume);
        assert!(
            matches!(refused, Err(Rejected::GateClosed(c)) if c.contains(Gate::InstallerConfigInvalid)),
            "{refused:?}"
        );
        assert!(house.h.control_frames_from(from).is_empty());
        house.gate(false);
        house.stays_asleep(200_000);
        assert_eq!(house.h.status(), by_nova(PauseCause::UserPause));
    });
}

/// "Resume cancelled by a closing gate", "Cancelled resume leaves an external stop".
#[test]
fn scenario_resume_cancelled_by_a_closing_gate() {
    each(|mode| {
        let mut house = stopped(mode);
        let from = house.h.sent.len();
        house.h.ctl.override_next("SC", Override::Mute);
        house.command(Command::SetPermanentLimit { limit_ma: 10_000 });
        house.command(Command::Resume);
        assert_eq!(house.wakes(from), 0, "`$SC` waits for its reply");
        house.gate(true);
        house.run(10_000);
        house.gate(false);
        house.stays_asleep(300_000);
        assert_eq!(house.h.status(), EXTERNAL);
        assert_eq!(house.h.ch.state(house.h.now).resume_at_ms, None);
        house.reboot();
        house.stays_asleep(200_000);
        assert_eq!(house.h.status(), EXTERNAL);
    });
}

// ---- Nova owns the controller button ---------------------------------------------------------

#[test]
fn scenario_button_disabled_at_sync() {
    each(|mode| assert_eq!(charging(mode).h.count(0, "FF B 0"), 1));
}

#[test]
fn scenarios_of_the_short_press() {
    each(|mode| {
        let mut house = charging(mode);
        let from = house.h.sent.len();
        house.press();
        assert_eq!(house.h.control_frames_from(from).first(), Some(&"FS"));
        assert_eq!(house.h.status(), by_nova(PauseCause::UserPause));

        // Too soon.
        let events = house.h.events.len();
        house.run(5_000);
        house.press();
        assert_eq!(
            button_action(&house, events),
            ButtonAction::ResumeRefusedTooSoon
        );
        house.stays_asleep(100_000);

        // With a closed gate.
        house.gate(true);
        let events = house.h.events.len();
        house.press();
        assert!(matches!(
            button_action(&house, events),
            ButtonAction::ResumeRefused(_)
        ));
        house.gate(false);
        house.stays_asleep(100_000);
        assert_eq!(house.h.status(), by_nova(PauseCause::UserPause));

        // Without waiting for the dwell.
        let from = house.h.sent.len();
        house.press();
        assert_eq!(house.wakes(from), 1);
        house.starts_once(from, 0);
    });
}

#[test]
fn scenario_short_press_while_held_after_a_reboot() {
    each(|mode| {
        let mut house = stopped(mode);
        house.reboot();
        house.stays_asleep(120_000);
        let from = house.h.sent.len();
        house.press();
        assert_eq!(house.h.count(from, "SB"), 1);
        house.starts_once(from, 0);
    });
}

/// Unplugged, in a fault, and a long press: reported only.
#[test]
fn scenarios_of_a_press_that_is_only_reported() {
    each(|mode| {
        for case in 0..3 {
            let mut house = charging(mode);
            match case {
                0 => {
                    house.h.ctl.state = 0x01;
                    house.h.ctl.awake_state = 0x01;
                    let at = house.h.ctl.at_line();
                    house.h.inject(&at);
                }
                1 => {
                    let at = house.h.ctl.enter_fault(house.h.now, 0x06);
                    house.h.inject(&at);
                }
                _ => {}
            }
            let (from, events) = (house.h.sent.len(), house.h.events.len());
            let at = house.h.ctl.press_button(house.h.now, case == 2);
            house.h.inject(&at);
            assert_eq!(button_action(&house, events), ButtonAction::Reported);
            assert_eq!(house.wakes(from) + house.h.count(from, "FS"), 0);
        }
    });
}

#[test]
fn scenario_short_press_in_mode_off() {
    let mut house = charging(Case::Solar);
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    let events = house.h.events.len();
    house.press();
    assert_eq!(button_action(&house, events), ButtonAction::IgnoredModeOff);
    house.stays_asleep(200_000);
}

#[test]
fn scenarios_of_a_button_that_stays_local() {
    each(|mode| {
        let mut house = local_button(mode);
        assert!(house
            .h
            .has_event(EventKind::Warning(Warning::ButtonNotOwned)));
        house.press();
        house.run(1_000);
        assert_eq!(house.h.status(), EXTERNAL);
        house.stays_asleep(200_000);

        // "Local resume ends a user pause".
        let mut house = local_button(mode);
        house.command(Command::Pause);
        house.run(100_000);
        let from = house.h.sent.len();
        house.press();
        house.run(1_000);
        assert_ne!(house.h.status(), by_nova(PauseCause::UserPause));
        if !mode.by_the_sun() {
            assert_eq!(house.h.count(from, "FS"), 0);
            assert_eq!(house.h.status(), ChargeStatus::Charging);
        }
    });
}

#[test]
fn scenario_controller_wake_does_not_end_a_user_pause() {
    each(|mode| {
        let mut house = charging(mode);
        house.command(Command::Pause);
        house.run(100_000);
        let from = house.h.sent.len();
        assert!(house.h.ctl.wake_locally(house.h.now, Cause::Own));
        house.run(1_500);
        assert_eq!(house.h.count(from, "FS"), 1);
        assert_eq!(house.h.status(), by_nova(PauseCause::UserPause));
        house.stays_asleep(200_000);
    });
}

// ---- Nova resumes only what it paused or the user resumes -------------------------------------

#[test]
fn scenario_resume_after_off() {
    each(|mode| {
        let mut house = charging(mode);
        house.command(Command::SetMode(Mode::Off));
        house.stays_asleep(MIN_OFF_MS + 5_000);
        let (from, at) = (house.h.sent.len(), house.h.now);
        house.command(Command::SetMode(mode.mode()));
        house.starts_once(from, SUN_MS);
        let woke = house.first_wake(from).unwrap();
        if mode.by_the_sun() {
            assert!(woke >= at + 60_000);
        } else {
            assert_eq!(woke, at);
        }
    });
}

/// "Automatic resume waits for the dwell", "Controller reboot during the dwell".
#[test]
fn scenario_automatic_resume_waits_for_the_dwell() {
    each(|mode| {
        for reboot in [false, true] {
            let mut house = charging(mode);
            house.gate(true);
            house.run(5_000);
            assert_eq!(house.h.status(), by_nova(PauseCause::Gate));
            let from = house.h.sent.len();
            house.gate(false);
            let opened = house.h.now;
            if reboot {
                house.run(10_000);
                house.reboot();
            }
            // A reboot closes the heartbeat gate until the resync.
            house.starts_once(from, SUN_MS + 15_000);
            assert!(house.first_wake(from).unwrap() >= opened + DWELL_MS);
        }
    });
}

#[test]
fn scenario_flapping_gate() {
    each(|mode| {
        let mut house = charging(mode);
        let from = house.h.sent.len();
        for _ in 0..5 {
            house.gate(true);
            house.run(5_000);
            house.gate(false);
            house.run(5_000);
        }
        assert!(house.h.count(from, "FS") <= 1);
        assert_eq!(house.wakes(from), 0);
    });
}

// ---- Leaving mode Off is a resume ---------------------------------------------------------------

#[test]
fn scenario_after_off_an_external_stop_ends() {
    each(|mode| {
        let mut house = stopped(mode);
        // The same mode again resumes nothing.
        house.command(Command::SetMode(mode.mode()));
        house.stays_asleep(200_000);
        assert_eq!(house.h.status(), EXTERNAL);
        house.command(Command::SetMode(Mode::Off));
        house.stays_asleep(MIN_OFF_MS + 5_000);
        let from = house.h.sent.len();
        house.command(Command::SetMode(mode.mode()));
        house.starts_once(from, SUN_MS);
    });
}

#[test]
fn scenario_after_off_with_a_closed_gate_keeps_an_external_stop() {
    each(|mode| {
        let mut house = stopped(mode);
        house.command(Command::SetMode(Mode::Off));
        house.run(MIN_OFF_MS);
        house.h.ctl.mute = true;
        house.run(16_000);
        house.command(Command::SetMode(mode.mode()));
        let closed = house.h.ch.state(house.h.now).closed;
        assert!(closed.contains(Gate::ControllerFault), "{closed:?}");
        house.h.ctl.mute = false;
        house.stays_asleep(300_000);
        assert_eq!(house.h.status(), EXTERNAL);
        house.reboot();
        house.stays_asleep(200_000);
        assert_eq!(house.h.status(), EXTERNAL);
        // Until a resume.
        let from = house.h.sent.len();
        house.command(Command::Resume);
        house.starts_once(from, SUN_MS);
    });
}

#[test]
fn scenario_after_off_on_a_disabled_controller_resumes_nothing() {
    each(|mode| {
        let mut house = stopped(mode);
        house.command(Command::SetMode(Mode::Off));
        house.run(MIN_OFF_MS);
        house.h.ctl.state = 0xFF;
        let at = house.h.ctl.at_line();
        house.h.inject(&at);
        assert_eq!(house.h.status(), ChargeStatus::Disabled);
        let from = house.h.sent.len();
        house.command(Command::SetMode(mode.mode()));
        house.run(10_000);
        house.reboot();
        house.stays_asleep(200_000);
        assert_eq!(house.wakes(from), 0);
        assert_eq!(house.h.status(), EXTERNAL);
    });
}

#[test]
fn scenario_deferred_resume_cancelled_by_a_gate_keeps_the_external_stop() {
    each(|mode| {
        let mut house = charging(mode);
        house.stop_by_itself();
        house.command(Command::SetMode(Mode::Off));
        house.run(3_000);
        house.command(Command::SetMode(mode.mode()));
        if !mode.by_the_sun() {
            assert!(house.h.ch.state(house.h.now).resume_at_ms.is_some());
        }
        house.gate(true);
        house.run(3_000);
        house.gate(false);
        if mode.by_the_sun() {
            // From Off there is no sun yet, so its resume waited for it, and was Nova's pause
            // before the gate closed: "Another gate closes before the sun".
            assert_eq!(house.h.status(), by_nova(PauseCause::Gate));
            return;
        }
        house.stays_asleep(300_000);
        assert_eq!(house.h.status(), EXTERNAL);
        house.reboot();
        house.stays_asleep(200_000);
        house.command(Command::SetMode(Mode::Off));
        house.run(MIN_OFF_MS + 5_000);
        let from = house.h.sent.len();
        house.command(Command::SetMode(mode.mode()));
        house.starts_once(from, SUN_MS);
    });
}

// ---- Pause ownership survives a link cut -------------------------------------------------------

#[test]
fn scenario_nova_pause_survives_a_link_flap() {
    each(|mode| {
        let mut house = charging(mode);
        house.command(Command::SetMode(Mode::Off));
        house.run(3_000);
        house.link_flap();
        assert_eq!(house.h.status(), by_nova(PauseCause::ModeOff));
        house.run(MIN_OFF_MS);
        let from = house.h.sent.len();
        house.command(Command::SetMode(mode.mode()));
        house.starts_once(from, SUN_MS);
    });
}

/// "Resume accepted before the state report" with it.
#[test]
fn scenario_one_resume_per_decision() {
    each(|mode| {
        for reply in [Override::Ok(""), Override::Nk("")] {
            let mut house = charging(mode);
            house.gate(true);
            house.run(1_000);
            house.gate(false);
            let from = house.h.sent.len();
            house.h.ctl.override_next("FE", reply.clone());
            house.h.ctl.at_events = false;
            let mut resuming = false;
            house.run_with(200_000, |house| {
                resuming |= house.h.status() == by_nova(PauseCause::Resuming);
            });
            assert_eq!(resuming, matches!(reply, Override::Ok(_)), "{reply:?}");
            assert_eq!(house.wakes(from), 1, "{mode:?} {reply:?}");
            assert_eq!(house.h.status(), EXTERNAL);
            let from = house.h.sent.len();
            house.command(Command::Resume);
            house.starts_once(from, SUN_MS);
        }
    });
}

// ---- Minimum off time before a resume ----------------------------------------------------------

#[test]
fn scenario_resume_right_after_a_pause() {
    each(|mode| {
        let mut house = charging(mode);
        house.command(Command::Pause);
        house.run(10_000);
        let refused = house.h.command(Command::Resume);
        assert_eq!(refused, Err(Rejected::TooSoon { retry_after_s: 20 }));
        house.stays_asleep(100_000);
    });
}

#[test]
fn scenario_normal_right_after_off() {
    each(|mode| {
        let mut house = charging(mode);
        let from = house.h.sent.len();
        house.command(Command::SetMode(Mode::Off));
        let off = house.h.sent[house.h.index_of(from, "FS").unwrap()].at_ms;
        house.run(10_000);
        house.command(Command::SetMode(mode.mode()));
        house.starts_once(from, SUN_MS);
        let woke = house.first_wake(from).unwrap();
        assert!(woke >= off + MIN_OFF_MS);
        if !mode.by_the_sun() {
            assert_eq!(woke, off + MIN_OFF_MS);
        }
    });
}

#[test]
fn scenario_pause_resume_flood() {
    each(|mode| {
        let mut house = charging(mode);
        let from = house.h.sent.len();
        for i in 0..6_000 {
            let command = if i % 2 == 0 {
                Command::Pause
            } else {
                Command::Resume
            };
            let _ = house.h.command(command);
            house.run(100);
        }
        assert!(house.wakes(from) <= 20, "{}", house.wakes(from));
        assert!(house.wakes(from) > 0);
    });
}

// ---- Pause cause is reported -------------------------------------------------------------------

#[test]
fn scenario_power_restore_with_the_boot_lock() {
    each(|mode| {
        let mut ctl = controller();
        let _boot = ctl.boot(0, false);
        let mut house = mode.house(ctl);
        house.start();
        house.run(5_000);
        if !mode.by_the_sun() {
            assert_eq!(house.h.status(), by_nova(PauseCause::MinOffTime));
        } else {
            assert_eq!(house.h.status(), by_nova(PauseCause::Gate));
        }
        house.starts_once(0, SUN_MS);
        assert!(house.first_wake(0).unwrap() >= MIN_OFF_MS);
        // The wait for the sun releases the lock once, and the start is then `$FE` alone. Mode
        // Normal never slept: its `$SB` is the start.
        let at = |i: &usize| house.h.sent[*i].at_ms;
        let unlocks: Vec<u64> = house.h.unlocks.iter().map(at).collect();
        assert_eq!(unlocks.len(), usize::from(mode.by_the_sun()));
        assert!(unlocks.iter().all(|at| *at >= MIN_OFF_MS));
        assert_eq!(house.h.count(0, "SB"), 1);
        assert_eq!(house.h.count(0, "FE"), unlocks.len());
    });
}

// ---- A resume cancelled without a final answer keeps the external stop ---------------------------

#[test]
fn scenario_resume_cancelled_after_its_fe_got_no_answer() {
    each(|mode| {
        for reply in [Override::Mute, Override::BareNak] {
            let mut house = stopped(mode);
            let from = house.h.sent.len();
            house.h.ctl.override_next("FE", reply.clone());
            house.command(Command::Resume);
            house.gate(true);
            assert_eq!(house.h.status(), EXTERNAL, "{mode:?} {reply:?}");
            house.run(10_000);
            assert_eq!(house.h.status(), EXTERNAL, "{mode:?} {reply:?}");
            house.gate(false);
            house.run(300_000);
            assert_eq!(house.wakes(from), 1, "{mode:?} {reply:?}");
            assert_eq!(house.h.status(), EXTERNAL, "{mode:?} {reply:?}");
            let from = house.h.sent.len();
            house.command(Command::Resume);
            house.starts_once(from, SUN_MS);
        }
    });
}

#[test]
fn scenario_lost_fe_that_did_wake_the_controller() {
    each(|mode| {
        let mut house = stopped(mode);
        let from = house.h.sent.len();
        house.h.ctl.override_next("FE", Override::ReplyLost);
        house.command(Command::Resume);
        house.gate(true);
        house.run(10_000);
        assert_eq!(house.h.status(), by_nova(PauseCause::Gate));
        assert_eq!((house.wakes(from), house.h.ctl.state), (1, 0xFE));
        house.gate(false);
        let from = house.h.sent.len();
        house.starts_once(from, SUN_MS);
    });
}
