//! A house with solar panels around the charger (change `m2-solar-divert`, group 3): the grid
//! reading follows the car, which draws what the controller tells, up to a maximum.
use super::{config, normal, ChargerHarness, Grid, BY_USER};
use crate::link_support::{Cause, FakeController};
use evse_core::charger::{ChargeStatus, ChargerConfig, Command, Mode};
use evse_core::measurement::{PayloadError, Quantity, RangeUnit, RawReading};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::{Settings, State};
use rapi::link::Health;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sun {
    /// What the house exports without the car, W.
    Spare(i32),
    /// The meter says `unavailable`.
    Bad,
    /// The meter says nothing.
    Silent,
}

impl Sun {
    /// The message in W, `None` without one.
    fn told(self) -> Option<Result<i32, PayloadError>> {
        match self {
            Sun::Spare(w) => Some(Ok(w)),
            Sun::Bad => Some(Err(PayloadError::NotANumber)),
            Sun::Silent => None,
        }
    }
}

/// The topic of a home battery, apart from the grid's.
pub struct Battery {
    /// Its discharge, in the place of the spare power.
    pub power: Sun,
    pub period_ms: u64,
    next_reading: u64,
    /// Times of the readings: the discharge, `None` for a bad one.
    pub readings: Vec<(u64, Option<i32>)>,
}

pub struct House {
    pub h: ChargerHarness,
    pub sun: Sun,
    pub period_ms: u64,
    next_reading: u64,
    pub car_max_ma: u32,
    /// `$GG` has no value any more.
    pub gg_lost: bool,
    /// Times of the readings: the value without the car, `None` for a bad one.
    pub readings: Vec<(u64, Option<i32>)>,
    /// (time, what the car drew) at each step.
    pub car: Vec<(u64, u32)>,
    pub battery: Option<Battery>,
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
            gg_lost: false,
            readings: Vec::new(),
            car: Vec::new(),
            battery: None,
        }
    }

    /// A battery that neither gives nor takes yet, first read after `offset_ms`, and the topic of
    /// the solar power for the car, which tells the same sun as the grid meter.
    pub fn with_every_topic(mut self, period_ms: u64, offset_ms: u64) -> House {
        self.battery = Some(Battery {
            power: Sun::Spare(0),
            period_ms,
            next_reading: self.h.now + offset_ms,
            readings: Vec::new(),
        });
        let more = [Quantity::BatteryPower, Quantity::SolarPower];
        self.h.grid.as_mut().unwrap().configured |= more.iter().fold(0, |m, q| m | 1 << q.index());
        self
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
        self.h.ctl.gg_ma = Some(if self.gg_lost { -1 } else { car_ma as i32 });
        self.car.push((self.h.now, car_ma));
        self.read_battery();
        if self.h.now < self.next_reading {
            return;
        }
        self.next_reading = self.h.now + self.period_ms;
        self.reading();
    }

    fn read_battery(&mut self) {
        let now = self.h.now;
        let Some(battery) = self.battery.as_mut().filter(|b| now >= b.next_reading) else {
            return;
        };
        battery.next_reading = now + battery.period_ms;
        let Some(discharge) = battery.power.told() else {
            return;
        };
        battery.readings.push((now, discharge.ok()));
        self.put(Quantity::BatteryPower, discharge.map(|w| w * 1_000));
    }

    fn put(&mut self, quantity: Quantity, value: Result<i32, PayloadError>) {
        let reading = RawReading::live(value, self.h.now);
        self.h.grid.as_mut().unwrap().readings[quantity.index()] = Some(reading);
    }

    /// A reading now, whatever the period.
    pub fn reading(&mut self) {
        let Some(spare) = self.sun.told() else {
            return;
        };
        self.readings.push((self.h.now, spare.ok()));
        let phases = u32::from(self.h.ch.config().installer_phases);
        let car_mw = (self.car_ma() * 230 * phases) as i32;
        self.put(Quantity::GridPower, spare.map(|w| car_mw - w * 1_000));
        self.put(Quantity::SolarPower, spare.map(|w| w * 1_000));
    }

    /// A live message on a topic of the car, and the turn that takes it. At least a millisecond after
    /// all that came before.
    pub fn car_tells(&mut self, quantity: Quantity, payload: &str) {
        self.car_message(quantity, payload, false);
    }

    /// A message that the broker kept, and the turn that takes it.
    pub fn broker_replays(&mut self, quantity: Quantity, payload: &str) {
        self.car_message(quantity, payload, true);
    }

    fn car_message(&mut self, quantity: Quantity, payload: &str, retained: bool) {
        self.run(1);
        self.h
            .vehicle
            .tells(quantity, payload, retained, self.h.now);
        self.run(1);
    }

    /// The vehicle settings are stored: the values of the car are gone, and only they.
    pub fn store_vehicle(&mut self, unit: RangeUnit) {
        self.h.vehicle.store(unit);
        self.run(1);
    }

    /// The settings of MQTT or of the measurements are stored: every reading is gone.
    pub fn store_mqtt(&mut self) {
        let grid = self.h.grid.as_mut().unwrap();
        grid.rev += 1;
        grid.readings = [None; Quantity::COUNT];
        let unit = self.h.vehicle.unit();
        self.h.vehicle.store(unit);
        self.run(1);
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
            let battery = self.battery.as_ref().map(|b| b.next_reading);
            let next = battery.map_or(self.next_reading, |at| at.min(self.next_reading));
            let next = next.max(self.h.now + 1);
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
        self.h.wakes_from(from).count()
    }

    pub fn command(&mut self, cmd: Command) {
        if let Err(e) = self.h.command(cmd) {
            panic!("{cmd:?} at {}: {e:?}", self.h.now);
        }
    }

    /// A vehicle is there or not. A controller that is awake sees it at once.
    pub fn plug(&mut self, there: bool) {
        self.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
        if matches!(self.h.ctl.state, 0x01..=0x03) {
            let at = self.h.ctl.wake_by_itself(self.h.now);
            self.h.inject(&at);
        }
    }

    /// A short press of the button that Nova owns, or that acts on the controller.
    pub fn press(&mut self) {
        let at = self.h.ctl.press_button(self.h.now, false);
        self.h.inject(&at);
    }

    /// The controller goes to sleep by itself, and Nova reads it.
    pub fn stop_by_itself(&mut self) {
        let at = self.h.ctl.sleep_by_itself(self.h.now, Cause::Own);
        self.h.inject(&at);
        self.run(1_000);
        assert_eq!(self.h.status(), BY_USER);
    }

    /// The gate "installer configuration invalid".
    pub fn gate(&mut self, closed: bool) {
        self.h.set_installer_max(if closed { 0 } else { 32_000 });
    }

    /// The controller reboots into its boot lock.
    pub fn reboot(&mut self) {
        let at = self.h.ctl.boot(self.h.now, false);
        self.h.inject(&at);
        assert!(self.h.ctl.boot_locked);
    }

    /// Nova and the controller lose their power for `ms`, a hand-over note too. Nova finds its meter
    /// and the session limit as they were stored, so long before the cut.
    pub fn power_cut(&mut self, ms: u64, meter_age_ms: u64, limit_age_ms: u64) {
        let now = self.h.now;
        self.h.stored = self.h.flash.stored(now, meter_age_ms, limit_age_ms);
        let settings = self.h.ch.settings();
        self.h.now += ms;
        let _lost = self.h.ctl.boot(self.h.now, false);
        // As the firmware tells it from the reset cause.
        self.h.restart_nova_after_a_dip(settings);
    }

    /// Nova alone loses its supply for a moment.
    pub fn dip(&mut self) {
        let settings = self.h.ch.settings();
        self.h.restart_nova_after_a_dip(settings);
    }

    /// The line to the controller is cut until the link is down, then comes back.
    pub fn link_flap(&mut self) {
        self.h.ctl.mute = true;
        while self.h.health() != Health::Down {
            self.run(500);
        }
        self.h.ctl.mute = false;
        while self.h.health() != Health::Up {
            self.run(500);
        }
    }

    /// The first wake since `from`: its time.
    pub fn first_wake(&self, from: usize) -> Option<u64> {
        self.h.wakes_from(from).next().map(|f| f.at_ms)
    }

    /// One wake since `from`, that worked, `ms` from now at the latest and none after it.
    pub fn starts_once(&mut self, from: usize, ms: u64) {
        let end = self.h.now + ms;
        while self.first_wake(from).is_none() {
            assert!(
                self.h.now < end,
                "no wake: {:?}",
                self.h.ch.state(self.h.now)
            );
            self.run(500);
        }
        self.run(60_000);
        // A sleep under the boot lock takes both.
        let frames = self.h.control_frames_from(from);
        let wakes = |name| self.h.wakes_from(from).filter(|f| f.body == name).count();
        let wakes = (wakes("SB"), wakes("FE"));
        assert!(wakes.0 <= 1 && wakes.1 <= 1, "{frames:?}");
        assert_eq!(self.h.status(), ChargeStatus::Charging);
    }

    /// No wake for this long, but maybe the release of the boot lock.
    pub fn stays_asleep(&mut self, ms: u64) {
        let from = self.h.sent.len();
        self.run(ms);
        assert_eq!(
            self.wakes(from),
            0,
            "{:?}",
            self.h.control_frames_from(from)
        );
        assert!(matches!(self.h.ctl.state, 0x00 | 0xFE));
    }
}
