//! The solar cap alone, turn by turn, with the shedder that follows its inputs (change
//! `m2-solar-divert`, tasks 3.2 and 3.3).
#![allow(dead_code)]

use evse_core::constraints::CapState;
use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::shedder::{self, Shedder};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::{Battery, Charge, Reference, Settings, Solar, State, Turn};
use rapi::link::Observed;
pub use Quantity::{BatteryPower, GridPower, SolarPower};

pub const STEP_MS: u64 = 250;
const DWELL_MS: u64 = 30_000;

pub fn grid() -> Settings {
    Settings {
        enabled: true,
        ..Settings::DEFAULT
    }
}

pub fn battery(battery: Battery) -> Settings {
    Settings { battery, ..grid() }
}

pub fn solar_power() -> Settings {
    Settings {
        reference: Reference::SolarPower,
        ..grid()
    }
}

pub fn accepted(accepted_w: u32, settings: Settings) -> Settings {
    Settings {
        accepted_w,
        ..settings
    }
}

pub struct Unit {
    pub solar: Solar,
    pub shed: Shedder,
    pub settings: Settings,
    pub delay_s: u16,
    pub cells: [Option<RawReading>; Quantity::COUNT],
    pub configured: u8,
    pub rev: u32,
    pub phases: u8,
    pub voltage_mv: u32,
    pub selected: bool,
    /// What `$GG` tells each second; `None`: nothing comes.
    pub meter_ma: Option<i32>,
    pub heard: Option<Observed<i32>>,
    pub asked_ma: u32,
    pub charge: Charge,
    /// A charger around the cap: it asks for the cap, starts after the dwell, stops at 0. Off:
    /// the test sets `asked_ma` and `charge`.
    pub acts: bool,
    open_since: Option<u64>,
    /// Time and cap of each start, with `acts`.
    pub starts: Vec<(u64, u32)>,
    pub now: u64,
}

impl Unit {
    /// Mode Solar without a charge, single phase, 230 V, every topic configured.
    pub fn new(settings: Settings) -> Unit {
        Unit {
            solar: Solar::new(),
            shed: Shedder::new(),
            settings,
            delay_s: 90,
            cells: [None; Quantity::COUNT],
            configured: u8::MAX,
            rev: 1,
            phases: 1,
            voltage_mv: 230_000,
            selected: true,
            meter_ma: Some(0),
            heard: None,
            asked_ma: 0,
            charge: Charge::None,
            acts: true,
            open_since: None,
            starts: Vec::new(),
            now: 0,
        }
    }

    /// A charge that runs at `cap_ma` with the vehicle drawing `ev_ma`: mode Solar was chosen
    /// 100 s ago, over readings of `q` at `w` W every 10 s that allow it.
    pub fn charging(
        settings: Settings,
        cap_ma: u32,
        ev_ma: i32,
        readings: &[(Quantity, i32)],
    ) -> Unit {
        let mut u = Unit::new(settings);
        u.selected = false;
        u.acts = false;
        u.asked_ma = cap_ma;
        u.charge = Charge::Running;
        u.meter_ma = Some(ev_ma);
        u.feed(readings, 10_000, 30_000);
        u.selected = true;
        u.feed(readings, 10_000, 10_000);
        u.acts = true;
        u.feed(readings, 10_000, 90_000);
        assert_eq!(u.cap(), cap_ma, "the readings do not hold this current");
        assert_eq!(u.state(), State::Following);
        u
    }

    pub fn turn(&mut self) {
        if self.acts {
            self.ask();
        }
        self.shed.set_settings(Shedding {
            refresh_delay_s: self.delay_s,
            ..Shedding::DISABLED
        });
        self.shed.observe(self.rev, self.configured, &self.cells);
        self.shed.evaluate(&shedder::Turn {
            now_ms: self.now,
            meter: self.heard,
            commanded_ma: self.asked_ma,
            voltage_mv: self.voltage_mv,
            phases: self.phases,
        });
        self.solar.set_settings(self.settings);
        let turn = Turn {
            now_ms: self.now,
            selected: self.selected,
            asked_ma: self.asked_ma,
            charge: self.charge,
            settling: self.settling(),
            voltage_mv: self.voltage_mv,
            phases: self.phases,
        };
        let (inputs, ev) = self.shed.measured();
        self.solar.evaluate(&turn, inputs, ev);
        if self.acts {
            self.start();
        }
    }

    /// What the charger asks for at the start of a turn, from the cap of the turn before.
    fn ask(&mut self) {
        if self.cap() == 0 {
            self.charge = Charge::None;
        } else if self.charge == Charge::Starting {
            self.charge = Charge::Running;
        }
        self.asked_ma = match self.charge {
            Charge::None => 0,
            Charge::Starting | Charge::Running => self.cap(),
        };
    }

    /// Within 15 s of a start of its own.
    fn settling(&self) -> bool {
        let recent = |&(at, _): &(u64, u32)| self.now < at + 15_000;
        self.acts && self.charge != Charge::None && self.starts.last().is_some_and(recent)
    }

    /// The start command leaves after the readings of the turn were judged.
    fn start(&mut self) {
        if self.cap() == 0 {
            self.open_since = None;
            return;
        }
        let since = *self.open_since.get_or_insert(self.now);
        if self.charge == Charge::None && self.now >= since + DWELL_MS {
            self.starts.push((self.now, self.cap()));
            self.charge = Charge::Starting;
        }
    }

    /// Turns every [`STEP_MS`] for `ms`, a `$GG` at each whole second.
    pub fn run(&mut self, ms: u64) {
        self.run_with(ms, |_| {});
    }

    pub fn run_with(&mut self, ms: u64, mut check: impl FnMut(&mut Unit)) {
        let end = self.now + ms;
        while self.now < end {
            self.now = (self.now + STEP_MS).min(end);
            if self.now.is_multiple_of(1_000) {
                self.hear();
            }
            self.turn();
            check(self);
        }
    }

    pub fn hear(&mut self) {
        if let Some(value) = self.meter_ma {
            self.heard = Some(Observed {
                value,
                observed_at_ms: self.now,
            });
        }
    }

    /// A live value in W received now, not read yet.
    pub fn put(&mut self, q: Quantity, w: i32) {
        self.cells[q.index()] = Some(RawReading::live(Ok(w * 1000), self.now));
    }

    /// [`Unit::put`], read in this turn.
    pub fn live(&mut self, q: Quantity, w: i32) {
        self.put(q, w);
        self.turn();
    }

    pub fn error(&mut self, q: Quantity) {
        self.cells[q.index()] = Some(RawReading::live(Err(PayloadError::NotANumber), self.now));
        self.turn();
    }

    /// The same values received every `period_ms`, the first now, for `ms`.
    pub fn feed(&mut self, readings: &[(Quantity, i32)], period_ms: u64, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            for &(q, w) in readings {
                self.put(q, w);
            }
            self.turn();
            self.run(period_ms.min(end - self.now));
        }
    }

    pub fn cap(&self) -> u32 {
        self.solar.cap().value_ma().unwrap_or(0)
    }

    pub fn cap_state(&self) -> CapState {
        self.solar.cap()
    }

    pub fn state(&self) -> State {
        self.solar.status(self.shed.measured().0).state
    }

    pub fn hold_left_ms(&self) -> Option<u64> {
        let until = self.solar.hold_until_ms()?;
        Some(until.saturating_sub(self.now))
    }

    /// Exactly one start so far, at this current.
    pub fn started_once_at(&self) -> u32 {
        assert_eq!(self.starts.len(), 1, "{:?}", self.starts);
        self.starts[0].1
    }
}
