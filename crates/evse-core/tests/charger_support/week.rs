//! A house that knows the time and has a schedule (change `m2-schedule-boost`, group 3): Paris, a
//! week of January, 32 A on three phases (22 kW), and the vehicle shown by the EV-connected flag too.
use super::house::{controller, option_on, House, Sun};
use super::{by_nova, config, EXTERNAL};
use crate::link_support::{Cause, FakeController, Override};
use evse_core::charger::{
    ButtonAction, ChargeStatus, ChargerConfig, Command, EventKind, Mode, PauseCause, UserSettings,
};
use evse_core::constraints::Gate;
use evse_core::schedule::{Change, Schedule, Slot, Slots, Summer, Zone, ZoneName};
use evse_core::shedding::Settings as Shedding;

/// Monday 18 January 2027, 00:00 UTC.
const MONDAY: u64 = 1_800_230_400;
const EVERY_DAY: u8 = 127;
/// A pause of Nova's for a wait, its dwell included.
pub const WAITS: ChargeStatus = by_nova(PauseCause::Gate);
pub const BY_USER: ChargeStatus = by_nova(PauseCause::UserPause);
pub const NIGHT: Sun = Sun::Spare(-300);
/// 25 kW: 32 A.
pub const DAY: Sun = Sun::Spare(25_000);
/// Nothing is left for the car with [`shed`].
pub const HEAVY: Sun = Sun::Spare(-9_500);
/// 8 A.
pub const SOME: Sun = Sun::Spare(5_600);
pub const HOUR_MS: u64 = 3_600_000;
/// The minimum off time, the readings of a resync and the resume dwell.
pub const START_MS: u64 = 75_000;

/// Unix time of a local time; days from that Monday.
pub fn at(day: u64, hour: u64, minute: u64) -> u64 {
    MONDAY + ((day * 24 + hour) * 60 + minute) * 60 - 3_600
}

/// Every day.
pub fn slot(start: (u16, u16), end: (u16, u16)) -> Slot {
    Slot {
        days: EVERY_DAY,
        start_minute: start.0 * 60 + start.1,
        end_minute: end.0 * 60 + end.1,
    }
}

pub fn schedule(slots: &[Slot]) -> Schedule {
    let change = |month, minute| Change {
        month,
        week: 5,
        weekday: 7,
        minute,
    };
    Schedule {
        enabled: true,
        slots: Slots::new(slots).unwrap(),
        random_start_min: 0,
        zone: Some(Zone {
            name: ZoneName::new("Europe/Paris").unwrap(),
            offset_min: 60,
            summer: Some(Summer {
                offset_min: 120,
                start: change(3, 120),
                end: change(10, 180),
            }),
        }),
        ..Schedule::default()
    }
}

/// 22:00 to 06:00.
pub fn night() -> Schedule {
    schedule(&[slot((22, 0), (6, 0))])
}

/// 12:00 to 16:00.
pub fn afternoon() -> Schedule {
    schedule(&[slot((12, 0), (16, 0))])
}

pub fn or_sun(schedule: Schedule) -> Schedule {
    Schedule {
        sun_outside: true,
        ..schedule
    }
}

pub fn up_to(schedule: Schedule, goal_wh: u32) -> Schedule {
    Schedule {
        goal_wh: Some(goal_wh),
        ..schedule
    }
}

pub fn car() -> FakeController {
    let mut ctl = controller();
    ctl.ev_flag = true;
    ctl
}

/// Asleep before Nova starts, by something else.
pub fn stopped_car() -> FakeController {
    let mut ctl = car();
    let _before_nova = ctl.sleep_by_itself(0, Cause::Own);
    ctl
}

impl House {
    /// Started, with the time known from the first turn if `unix_s` is.
    pub fn with_schedule(
        ctl: FakeController,
        mode: Mode,
        schedule: Schedule,
        sun: Sun,
        unix_s: Option<u64>,
    ) -> House {
        House::with_schedule_on(3, ctl, mode, schedule, sun, unix_s)
    }

    pub fn with_schedule_on(
        phases: u8,
        ctl: FakeController,
        mode: Mode,
        schedule: Schedule,
        sun: Sun,
        unix_s: Option<u64>,
    ) -> House {
        let cfg = ChargerConfig {
            installer_phases: phases,
            ..config()
        };
        House::with_schedule_of(cfg, ctl, mode, schedule, sun, unix_s)
    }

    pub fn with_schedule_of(
        cfg: ChargerConfig,
        ctl: FakeController,
        mode: Mode,
        schedule: Schedule,
        sun: Sun,
        unix_s: Option<u64>,
    ) -> House {
        let mut house = House::with(cfg, option_on(), mode, sun, ctl);
        house.h.schedule = schedule;
        house.h.stops = true;
        house.h.hand_over_grid();
        if let Some(unix_s) = unix_s {
            house.h.set_wall_clock(unix_s);
        }
        house.start();
        house.run(10_000);
        house
    }

    /// Mode Scheduled with a car that charges if it may.
    pub fn scheduled(schedule: Schedule, sun: Sun, unix_s: u64) -> House {
        House::with_schedule(car(), Mode::Scheduled, schedule, sun, Some(unix_s))
    }

    pub fn until(&mut self, unix_s: u64) {
        let now = self.h.unix_now_s().expect("the time");
        assert!(unix_s >= now, "already past");
        self.run((unix_s - now) * 1_000);
    }

    /// Quiet hours in one step, in which Nova has no turn; then a minute to read everything again.
    pub fn skip_until(&mut self, unix_s: u64) {
        let now = self.h.unix_now_s().expect("the time");
        assert!(unix_s >= now, "already past");
        self.h.jump((unix_s - now) * 1_000);
        self.run(60_000);
    }

    /// Until it holds: the time it took.
    pub fn until_it(&mut self, max_ms: u64, holds: impl Fn(&House) -> bool) -> u64 {
        let from = self.h.now;
        while !holds(self) {
            let state = self.h.ch.state(self.h.now);
            assert!(self.h.now < from + max_ms, "not in {max_ms} ms: {state:?}");
            self.run(100);
        }
        self.h.now - from
    }

    pub fn closed(&self) -> Vec<Gate> {
        self.h.ch.state(self.h.now).closed.iter().collect()
    }

    pub fn is_charging(&self) -> bool {
        self.h.status() == ChargeStatus::Charging
    }

    /// Energy of the session, Wh.
    pub fn session_wh(&self) -> i128 {
        let energy = self.h.ch.state(self.h.now).energy;
        self.h.limit.session_wh(&energy).expect("a session")
    }

    /// `cmd` sends a `$FE` whose answer is lost, and the link never sends it again nor goes down: the
    /// controller refuses each `$SC` before it without telling its current, and answers the rest. The
    /// link is written for that answer, but no known controller gives it. Lost answers alone take the
    /// link down before: `charger_schedule`, `a_noisy_line_leaves_no_start_without_an_answer_for_15_s`.
    pub fn start_unanswered(&mut self, cmd: Command) {
        let from = self.h.sent.len();
        self.h.ctl.override_next("FE", Override::Mute);
        self.command(cmd);
        assert_eq!(
            self.h.count(from, "FE"),
            1,
            "{:?}",
            self.h.bodies_from(from)
        );
        self.refuse_currents();
    }

    /// The rest of it, once that `$FE` left.
    pub fn refuse_currents(&mut self) {
        for _ in 0..200 {
            self.h.ctl.override_next("SC", Override::Nk(""));
        }
    }

    /// Nova and the controller lose their power; the time is known again at once.
    pub fn power_cut_until(&mut self, unix_s: u64, meter_age_ms: u64) {
        let now = self.h.unix_now_s().expect("the time");
        self.power_cut((unix_s - now) * 1_000, meter_age_ms, 0);
        self.h.set_wall_clock(unix_s);
    }

    pub fn settings_with(&self, mode: Mode) -> UserSettings {
        UserSettings {
            mode,
            ..self.h.ch.settings()
        }
    }
}

/// Mode Scheduled, on Monday at 19:00: Nova waits for the slot of [`night`] for minutes.
pub fn waiting() -> House {
    let mut house = House::scheduled(night(), NIGHT, at(0, 18, 50));
    house.until(at(0, 19, 0));
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    house
}

/// The same with an external stop.
pub fn stopped() -> House {
    let start = Some(at(0, 18, 50));
    let mut house = House::with_schedule(stopped_car(), Mode::Scheduled, night(), NIGHT, start);
    house.until(at(0, 19, 0));
    assert_eq!(house.h.status(), EXTERNAL);
    house
}

/// The slot of [`night`] on that Monday starts the charge by itself.
pub fn next_slot_starts(house: &mut House) {
    house.until(at(0, 21, 59));
    let from = house.h.sent.len();
    house.until(at(0, 22, 0));
    assert_eq!(house.wakes(from), 0, "before the slot");
    house.starts_once(from, 60_000);
}

pub fn next_slot_starts_nothing(house: &mut House) {
    let unix_s = house.h.unix_now_s().expect("the time");
    house.stays_asleep((at(0, 22, 30) - unix_s) * 1_000);
}

pub fn press(house: &mut House) -> ButtonAction {
    let from = house.h.events.len();
    house.press();
    let mut actions = house.h.events[from..].iter().filter_map(|e| match e.kind {
        EventKind::Button { action, .. } => Some(action),
        _ => None,
    });
    actions.next().expect("no button event")
}

/// Load shedding that leaves nothing with [`HEAVY`], and everything with [`NIGHT`].
pub fn shed(house: &mut House) {
    *house.shedding() = Shedding {
        enabled: true,
        power_limit_w: 9_000,
        rise_filter_s: 0,
        ..Shedding::DISABLED
    };
}
