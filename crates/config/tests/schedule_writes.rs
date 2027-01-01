//! What mode Scheduled and Boost write to flash (change `m2-schedule-boost`, INV8): the writes of each
//! record, counted against the same charge without slots or Boost. The manager follows a real
//! `Charger`; the flash writer is run inline. Specs `charge-schedule`, "The schedule writes only when
//! it is changed", and `boost`, "Boost writes nothing". L1.
#[path = "../../evse-core/tests/charger_support/mod.rs"]
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::House;
use charger_support::week::{at, car, night, schedule, slot, HOUR_MS, NIGHT, START_MS};
use config::{ConfigManager, Op, OpResult, RecordKey, Step};
use evse_core::charger::{Command, LimitValue, Mode};
use evse_core::constraints::Gate;

struct Nova {
    house: House,
    m: ConfigManager,
    /// Writes and erases of (user record, energy meter, any other).
    writes: (usize, usize, usize),
}

fn follow(m: &mut ConfigManager, writes: &mut (usize, usize, usize), house: &House) {
    let now = house.h.now;
    let state = house.h.ch.state(now);
    let limit = house.h.ch.session_limit().map(|v| v.limit);
    m.observe_user(now, &state.settings, limit, false);
    let _ = m.observe_energy(now, now, &state.energy, None);
    for _ in 0..20 {
        let key = match m.poll_write(now) {
            Some(Step::History(op)) => panic!("no history here: {op:?}"),
            Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
            None => return,
            Some(Step::Report(_)) => continue,
            Some(Step::Run(op)) => match op {
                Op::Write { .. } | Op::Erase { .. } => op.key(),
            },
        };
        match key {
            RecordKey::User => writes.0 += 1,
            RecordKey::Energy => writes.1 += 1,
            _ => writes.2 += 1,
        }
        m.done(now, key, OpResult::unlatched(true));
    }
    panic!("more than 20 flash operations at {now} ms");
}

impl Nova {
    /// A house that has run for minutes, and nothing left to write.
    fn new(mut house: House) -> Nova {
        house.period_ms = 600_000;
        let mut m = ConfigManager::load(&[], [0xa1, 0xb2, 0xc3]);
        m.image_confirmed();
        let mut nova = Nova {
            house,
            m,
            writes: (0, 0, 0),
        };
        nova.run(600_000);
        nova.writes = (0, 0, 0);
        nova
    }

    fn run(&mut self, ms: u64) {
        let (m, writes) = (&mut self.m, &mut self.writes);
        self.house.run_with(ms, |house| follow(m, writes, house));
    }

    fn until(&mut self, unix_s: u64) {
        let now = self.house.h.unix_now_s().expect("the time");
        self.run((unix_s - now) * 1_000);
    }

    /// Quiet hours in one step.
    fn skip_until(&mut self, unix_s: u64) {
        self.house.skip_until(unix_s);
        self.run(1);
    }

    fn command(&mut self, cmd: Command) {
        self.house.command(cmd);
        follow(&mut self.m, &mut self.writes, &self.house);
    }
}

/// In mode Normal the user starts and ends the same charges, at the same times.
#[test]
fn scenario_a_week_of_slots() {
    let slots = schedule(&[slot((6, 0), (6, 10)), slot((22, 0), (22, 10))]);
    let start = Some(at(0, 5, 0));
    let house = House::scheduled(slots, NIGHT, at(0, 5, 0));
    let mut with = Nova::new(house);
    let house = House::with_schedule(car(), Mode::Normal, slots, NIGHT, start);
    let mut without = Nova::new(house);
    without.command(Command::Pause);
    let rev = with.house.h.ch.state(with.house.h.now).settings_rev;
    for day in 0..7 {
        for hour in [6, 22] {
            with.skip_until(at(day, hour, 0) - 120);
            let from = with.house.h.sent.len();
            with.until(at(day, hour, 5));
            assert!(with.house.is_charging(), "day {day}, {hour} h");
            let start_ms = with.house.first_wake(from).unwrap();
            with.until(at(day, hour, 11));
            assert_eq!(with.house.closed(), [Gate::Schedule]);
            let stop = with.house.h.index_of(from, "FS").unwrap();
            let stop_ms = with.house.h.sent[stop].at_ms;

            without.skip_until(at(day, hour, 0) - 120);
            without.run(start_ms - without.house.h.now);
            without.command(Command::Resume);
            without.run(stop_ms - without.house.h.now);
            without.command(Command::Pause);
            without.until(at(day, hour, 11));
        }
    }
    with.run(600_000);
    without.run(600_000);
    assert_eq!((with.writes.0, with.writes.2), (0, 0));
    assert_eq!(with.house.h.ch.state(with.house.h.now).settings_rev, rev);
    assert!(with.writes.1 > 14 && with.writes.1.abs_diff(without.writes.1) <= 2);
    eprintln!("a week: {:?} against {:?}", with.writes, without.writes);
}

#[test]
fn scenario_boost_flood() {
    let house = House::with_schedule(car(), Mode::Solar, night(), NIGHT, Some(at(0, 12, 0)));
    let mut nova = Nova::new(house);
    for i in 0..600 {
        nova.command(if i % 2 == 0 {
            Command::Boost { duration_s: None }
        } else {
            Command::StopBoost
        });
        nova.run(1_000);
    }
    nova.run(HOUR_MS);
    assert_eq!((nova.writes.0, nova.writes.2), (0, 0));
}

/// Both sleep before, and are paused an hour later.
#[test]
fn scenario_same_charge_with_and_without_a_boost() {
    let writes = |mode, start, stop: Option<Command>| {
        let house = House::with_schedule(car(), mode, night(), NIGHT, Some(at(0, 12, 0)));
        let mut nova = Nova::new(house);
        if mode == Mode::Normal {
            nova.command(Command::Pause);
        }
        nova.run(2 * HOUR_MS);
        nova.writes = (0, 0, 0);
        nova.command(start);
        nova.run(1_000);
        assert!(nova.house.is_charging());
        nova.run(HOUR_MS - 1_000);
        if let Some(stop) = stop {
            nova.command(stop);
        }
        nova.run(HOUR_MS);
        assert!(!nova.house.is_charging());
        nova.writes
    };
    let boost = Command::Boost {
        duration_s: Some(3_600),
    };
    let normal = writes(Mode::Normal, Command::Resume, Some(Command::Pause));
    assert_eq!(writes(Mode::Solar, boost, None), normal);
    assert_eq!((normal.0, normal.2), (0, 0));
    assert!((11..=14).contains(&normal.1), "{normal:?}");
}

/// The one write a Boost may cause: a reached session limit that it ends.
#[test]
fn a_boost_that_ends_a_session_limit_writes_that_only() {
    let house = House::with_schedule(car(), Mode::Scheduled, night(), NIGHT, Some(at(0, 12, 0)));
    let mut nova = Nova::new(house);
    nova.command(Command::Boost { duration_s: None });
    nova.command(Command::SetSessionLimit(LimitValue::EnergyWh(1_000)));
    nova.run(600_000);
    assert_eq!(nova.house.closed(), [Gate::SessionLimit]);
    let before = nova.writes.0;
    nova.command(Command::Boost { duration_s: None });
    nova.run(START_MS);
    assert!(nova.house.is_charging());
    assert_eq!(nova.writes.0, before + 1);
}
