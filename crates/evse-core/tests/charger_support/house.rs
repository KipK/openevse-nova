//! A house with solar panels around the charger (change `m2-solar-divert`, group 3): the grid
//! reading follows the car, which draws what the controller tells, up to a maximum.
use super::{config, normal, ChargerHarness, Grid};
use crate::link_support::FakeController;
use evse_core::charger::{ChargerConfig, Command, Mode};
use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::{Settings, State};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sun {
    /// What the house exports without the car, W.
    Spare(i32),
    /// The meter says `unavailable`.
    Bad,
    /// The meter says nothing.
    Silent,
}

pub struct House {
    pub h: ChargerHarness,
    pub sun: Sun,
    pub period_ms: u64,
    next_reading: u64,
    pub car_max_ma: u32,
    /// Times of the readings: the value without the car, `None` for a bad one.
    pub readings: Vec<(u64, Option<i32>)>,
    /// (time, what the car drew) at each step.
    pub car: Vec<(u64, u32)>,
}

pub fn option_on() -> Settings {
    Settings {
        enabled: true,
        ..Settings::DEFAULT
    }
}

pub fn controller() -> FakeController {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl
}

impl House {
    /// The option on, the given mode, a controller that charges, a meter of 10 s. Not started.
    pub fn new(settings: Settings, mode: Mode, sun: Sun) -> House {
        House::with(config(), settings, mode, sun, controller())
    }

    pub fn with(
        cfg: ChargerConfig,
        settings: Settings,
        mode: Mode,
        sun: Sun,
        ctl: FakeController,
    ) -> House {
        let user = evse_core::charger::UserSettings {
            mode,
            ..normal(cfg.installer_max_ma)
        };
        let mut h = ChargerHarness::new(cfg, user, ctl);
        let mut grid = Grid::new(Shedding::DISABLED);
        grid.solar = settings;
        grid.configured = 1 << Quantity::GridPower.index();
        h.grid = Some(grid);
        House {
            h,
            sun,
            period_ms: 10_000,
            next_reading: 0,
            car_max_ma: 32_000,
            readings: Vec::new(),
            car: Vec::new(),
        }
    }

    /// Mode Solar in full sun, 9 A, charging for a minute.
    pub fn charging(settings: Settings) -> House {
        let mut house = House::new(settings, Mode::Solar, Sun::Spare(2_100));
        house.start();
        house.until_charging();
        house.run(60_000);
        assert_eq!(house.cap(), 9_000);
        house
    }

    /// Mode Solar without sun, Nova's pause, for two minutes.
    pub fn at_night(settings: Settings) -> House {
        let mut house = House::new(settings, Mode::Solar, Sun::Spare(-300));
        house.start();
        house.run(120_000);
        assert_eq!((house.cap(), house.h.ctl.state), (0, 0xFE));
        house
    }

    pub fn start(&mut self) {
        self.next_reading = self.h.now;
        self.read();
        self.h.start();
    }

    pub fn until_charging(&mut self) {
        let from = self.h.now;
        while self.h.ctl.state != 0x03 || self.cap() == 0 {
            self.run(1_000);
            assert!(self.h.now < from + 200_000, "no charge");
        }
    }

    pub fn settings(&mut self) -> &mut Settings {
        &mut self.h.grid.as_mut().unwrap().solar
    }

    pub fn shedding(&mut self) -> &mut Shedding {
        &mut self.h.grid.as_mut().unwrap().settings
    }

    fn car_ma(&self) -> u32 {
        if self.h.ctl.state == 0x03 {
            (u32::from(self.h.ctl.capacity_a) * 1_000).min(self.car_max_ma)
        } else {
            0
        }
    }

    /// The car draws, and the meter reads if it is due. Taken by the next control turn.
    fn read(&mut self) {
        let car_ma = self.car_ma();
        self.h.ctl.gg_ma = Some(car_ma as i32);
        self.car.push((self.h.now, car_ma));
        if self.h.now < self.next_reading {
            return;
        }
        self.next_reading = self.h.now + self.period_ms;
        self.reading();
    }

    /// A reading now, whatever the period.
    pub fn reading(&mut self) {
        let value = match self.sun {
            Sun::Spare(w) => {
                let phases = u32::from(self.h.ch.config().installer_phases);
                Ok((self.car_ma() * 230 * phases) as i32 - w * 1_000)
            }
            Sun::Bad => Err(PayloadError::NotANumber),
            Sun::Silent => return,
        };
        let spare = match self.sun {
            Sun::Spare(w) => Some(w),
            _ => None,
        };
        self.readings.push((self.h.now, spare));
        let grid = self.h.grid.as_mut().unwrap();
        grid.readings[Quantity::GridPower.index()] = Some(RawReading::live(value, self.h.now));
    }

    /// The sun changes, and the meter tells it now.
    pub fn sun(&mut self, sun: Sun) {
        self.sun = sun;
        self.next_reading = self.h.now;
        self.run(1);
    }

    pub fn run(&mut self, ms: u64) {
        self.run_with(ms, |_| {});
    }

    /// Steps of 500 ms at most, `check` after each.
    pub fn run_with(&mut self, ms: u64, mut check: impl FnMut(&mut House)) {
        let end = self.h.now + ms;
        while self.h.now < end {
            self.read();
            let next = self.next_reading.max(self.h.now + 1);
            self.h.advance((next.min(end) - self.h.now).min(500));
            check(self);
        }
    }

    pub fn cap(&self) -> u32 {
        self.h.solar_cap_ma().expect("not in mode Solar")
    }

    pub fn state(&self) -> State {
        self.h.ch.solar_status().state
    }

    pub fn wakes(&self, from: usize) -> usize {
        self.h.count(from, "FE") + self.h.count(from, "SB")
    }

    pub fn command(&mut self, cmd: Command) {
        if let Err(e) = self.h.command(cmd) {
            panic!("{cmd:?} at {}: {e:?}", self.h.now);
        }
    }
}
