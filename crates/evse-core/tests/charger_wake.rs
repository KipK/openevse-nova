//! Vehicle wake through the charger and the controller model. The clock stops at each
//! exchange so even the two frames of a switch-off can be inspected separately.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::week::{at, night};
use charger_support::{by_nova, config, normal, BY_USER};
use evse_core::charger::{
    BadgeTap, ChargeStatus, Charger, Command, LimitValue, Mode, PauseCause, Rejected, RfidInput,
    RfidPolicy, StartHint, TapEffect, VehicleWake, WakeOptions, HOLD_MAX_MS,
};
use evse_core::constraints::{CapSource, Gate};
use evse_core::measurement::{Quantity, RawReading};
use evse_core::schedule::Schedule;
use evse_core::shedding::{Fallback, Settings as Shedding};
use link_support::{Cause, FakeController, Override};
use proptest::prelude::*;
use rapi::link::{ConsoleRequest, CONSOLE_SEND_WINDOW_MS};
use rapi::ConsoleCommand;

const BOTH: WakeOptions = WakeOptions {
    wake_vehicle: true,
    short_charge: true,
    manual_start: false,
};

// The regular charger's test oracle excludes both $FD and starts outside a slot.
// Here the fake's command log and actual relay state are the oracle.
struct Rig {
    ch: Charger,
    ctl: FakeController,
    now: u64,
    /// What the house exports without the car, W; `None`: no meter.
    spare_w: Option<i32>,
    next_reading_ms: u64,
    readings: [Option<RawReading>; Quantity::COUNT],
    /// Time between the choice of a `$FD` and its write.
    stall_ms: u64,
}

/// Leaves nothing for the car with [`LIMIT_9_KW`].
const HEAVY_W: i32 = -9_500;
const LIGHT_W: i32 = -300;
/// 9 A.
const SUN_W: i32 = 2_100;
const LIMIT_9_KW: Shedding = Shedding {
    enabled: true,
    power_limit_w: 9_000,
    refresh_delay_s: 90,
    fallback: Fallback::Stop,
    rise_filter_s: 0,
    ..Shedding::DISABLED
};

/// Nova just started, with free access.
fn booted(mode: Mode) -> Charger {
    let mut settings = normal(16_000);
    settings.mode = mode;
    let mut ch = Charger::new(config(), settings);
    ch.restore_rfid(RfidPolicy::FREE);
    ch
}

fn charger(mode: Mode, options: WakeOptions) -> Charger {
    let mut ch = booted(mode);
    ch.set_wake_options(options);
    ch.set_schedule(night());
    ch.set_wall_clock(0, at(0, 19, 0));
    ch
}

impl Rig {
    fn new(mode: Mode, pilot: u8, options: WakeOptions) -> Self {
        Self::start(charger(mode, options), pilot)
    }

    fn start(ch: Charger, pilot: u8) -> Self {
        let mut ctl = FakeController::idle_v9();
        ctl.at_events = true;
        ctl.ev_flag = true;
        ctl.state = pilot;
        ctl.awake_state = pilot;
        let mut rig = Rig {
            ch,
            ctl,
            now: 0,
            spare_w: None,
            next_reading_ms: 0,
            readings: [None; Quantity::COUNT],
            stall_ms: 0,
        };
        rig.run(45_000);
        rig
    }

    /// Load shedding and solar charging on one meter, which tells `spare_w` now.
    fn house(&mut self, spare_w: i32) {
        self.ch.set_shedding(LIMIT_9_KW);
        self.ch.set_solar(charger_support::house::option_on());
        self.spare_w = Some(spare_w);
        self.next_reading_ms = self.now;
        self.turn();
    }

    /// The grid meter tells its power every 10 s. The car draws all that it may.
    fn read_meter(&mut self) {
        let Some(spare_w) = self.spare_w else {
            return;
        };
        let car_ma = if self.ctl.state == 3 {
            i32::from(self.ctl.capacity_a) * 1_000
        } else {
            0
        };
        self.ctl.gg_ma = Some(car_ma);
        if self.now >= self.next_reading_ms {
            self.next_reading_ms = self.now + 10_000;
            let grid_mw = car_ma * 230 - spare_w * 1_000;
            let reading = RawReading::live(Ok(grid_mw), self.now);
            self.readings[Quantity::GridPower.index()] = Some(reading);
        }
        let configured = 1 << Quantity::GridPower.index() | 1 << Quantity::GridOverrun.index();
        self.ch.observe_grid(1, configured, &self.readings, 15);
    }

    /// The overrun signal comes on and the meter dies, with the fallback `min`: 0 A 90 s later.
    fn overrun(&mut self) {
        self.ch.set_shedding(Shedding {
            fallback: Fallback::Min,
            ..LIMIT_9_KW
        });
        self.next_reading_ms = u64::MAX;
        self.signal(true);
    }

    fn signal(&mut self, on: bool) {
        let value = if on { 1_000 } else { 0 };
        self.readings[Quantity::GridOverrun.index()] = Some(RawReading::live(Ok(value), self.now));
        self.turn();
    }

    fn turn(&mut self) {
        self.ctl.tick(self.now);
        self.read_meter();
        let report = self.ctl.take_wake_at();
        if !report.is_empty() {
            self.ch.handle_bytes(self.now, &report);
        }
        self.ch.handle_tick(self.now);
        for _ in 0..64 {
            let Some(frame) = self.ch.poll_transmit(self.now) else {
                return;
            };
            // As the firmware: the question comes right before the write.
            if self.ch.link().switch_off_pending() {
                self.now += self.stall_ms;
                self.ctl.tick(self.now);
                if !self.ch.confirm_switch_off(self.now) {
                    continue;
                }
                assert!(!self.ctl.relay_closed(), "$FD under load at {}", self.now);
            }
            self.ctl.from_console = self.ch.console_send_by().is_some();
            let chunks = self.ctl.on_frame_chunks(self.now, frame.as_bytes());
            self.ctl.from_console = false;
            for bytes in chunks {
                self.ch.handle_bytes(self.now, &bytes);
            }
        }
        panic!("link failed to idle at {}", self.now);
    }

    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        self.turn();
        while self.now < end {
            self.now = (self.now + 250).min(end);
            self.turn();
        }
    }

    fn pilot(&mut self, state: u8) {
        self.ctl.awake_state = state;
        if matches!(self.ctl.state, 1..=3) {
            self.ctl.state = state;
        }
        let bytes = self.ctl.at_line();
        self.ch.handle_bytes(self.now, &bytes);
        self.turn();
    }

    /// One reading of state A, then state B again, with no frame between.
    fn blip(&mut self) {
        assert_eq!(self.ctl.state, 2);
        for state in [1, 2] {
            self.ctl.state = state;
            self.ctl.awake_state = state;
            let bytes = self.ctl.at_line();
            self.ch.handle_bytes(self.now, &bytes);
        }
        self.turn();
    }

    fn console(&mut self, text: &str) {
        let request = ConsoleRequest {
            id: 1,
            command: ConsoleCommand::parse(text.as_bytes()).unwrap(),
            send_by_ms: self.now + CONSOLE_SEND_WINDOW_MS,
        };
        self.ch.console_submit(self.now, request).unwrap();
        self.turn();
    }

    /// Nova restarts in mode Normal, the controller goes on.
    fn restart_nova(&mut self) {
        let mut ch = booted(Mode::Normal);
        ch.set_wake_options(BOTH);
        self.ch = ch;
    }

    /// The slot in force ends, and the minimum off time passes.
    fn end_slot(&mut self) {
        self.ch.set_wall_clock(self.now, at(1, 6, 0));
        self.run(35_000);
        assert_eq!(self.ctl.state, 0xfe);
    }

    fn next_slot(&mut self) {
        self.ch.set_wall_clock(self.now, at(1, 22, 0));
        self.run(31_000);
    }

    fn command(&mut self, cmd: Command) {
        self.ch.command(self.now, cmd).unwrap();
        self.turn();
    }

    /// A badge is needed from now on; `tap`: one is presented.
    fn access(&mut self, tap: bool) -> Option<TapEffect> {
        let input = RfidInput {
            policy: RfidPolicy {
                required: true,
                required_rev: 1,
                ..RfidPolicy::FREE
            },
            polled_at_ms: Some(self.now),
            revoked: 0,
            tap: tap.then_some(BadgeTap {
                slot: 0,
                at_ms: self.now,
            }),
        };
        let effect = self.ch.observe_rfid(self.now, &input);
        self.turn();
        effect
    }

    fn times(&self, frame: &str) -> Vec<u64> {
        self.ctl
            .log
            .iter()
            .filter_map(|(t, s)| (s == frame).then_some(*t))
            .collect()
    }

    fn wake(&self) -> Option<VehicleWake> {
        self.ch.state(self.now).vehicle_wake
    }

    fn offer() -> Self {
        Self::new(Mode::Scheduled, 2, BOTH).offered()
    }

    /// The same with load shedding on, far from its limit.
    fn offer_in_a_house() -> Self {
        let mut rig = Self::new(Mode::Scheduled, 2, BOTH);
        rig.house(LIGHT_W);
        rig.run(30_000);
        rig.offered()
    }

    /// The slot starts, and Nova offers the charge.
    fn offered(self) -> Self {
        let mut rig = self;
        assert!(rig.ch.state(rig.now).closed.contains(Gate::Schedule));
        rig.ch.set_wall_clock(rig.now, at(0, 22, 0));
        rig.run(31_000);
        assert_eq!(rig.times("FE").len(), 1);
        rig
    }

    /// Both tries have failed.
    fn given_up() -> Self {
        let mut rig = Self::offer();
        rig.run(280_000);
        assert_eq!(rig.wake(), Some(VehicleWake::NoAnswer));
        assert_eq!(rig.times("FD").len(), 2);
        rig
    }

    fn switching() -> Self {
        let mut rig = Self::offer();
        rig.run(92_000);
        assert_eq!(rig.ctl.state, 0xff);
        assert_eq!(rig.wake(), Some(VehicleWake::Waking));
        let state = rig.ch.state(rig.now);
        assert_eq!(state.status, by_nova(PauseCause::Resuming));
        assert_eq!(state.vehicle_connected, None);
        assert_eq!(state.energy.presence, Some(true));
        rig
    }
}

#[test]
fn scenario_vehicle_that_never_starts() {
    let mut r = Rig::offer();
    let first = r.times("FE")[0];
    r.run(280_000);
    let fs = r.times("FS");
    let fd = r.times("FD");
    let fe = r.times("FE");
    assert_eq!((fs.len(), fd.len(), fe.len()), (3, 2, 3));
    for (i, off) in [10_000, 30_000].into_iter().enumerate() {
        assert!((60_000..=62_000).contains(&(fs[i + 1] - fe[i])));
        assert!((30_000..=31_000).contains(&(fd[i] - fs[i + 1])));
        assert!((off..=off + 1_000).contains(&(fe[i + 1] - fd[i])));
    }
    assert!(r.now >= first + 280_000);
    assert_eq!(r.wake(), Some(VehicleWake::NoAnswer));
    assert_eq!(r.ch.state(r.now).status, ChargeStatus::Connected);
    r.run(300_000);
    assert_eq!((r.times("FS"), r.times("FD"), r.times("FE")), (fs, fd, fe));
    r.pilot(3);
    assert_eq!(r.wake(), None);
}

#[test]
fn scenario_vehicle_that_starts_by_itself_or_at_the_second_offer() {
    for delay in [7_000, 107_000] {
        let mut r = Rig::offer();
        r.run(delay);
        r.pilot(3);
        r.run(70_000);
        assert_eq!(r.wake(), None);
        assert_eq!(r.times("FD").len(), usize::from(delay > 60_000));
        assert_eq!(r.ctl.state, 3);
    }
}

#[test]
fn scenario_lost_pause_is_retried() {
    let mut r = Rig::offer();
    r.ctl.override_next("FS", Override::Mute);
    r.run(100_000);
    assert!(r.times("FS").len() >= 3);
    assert_eq!(r.times("FD").len(), 1);
}

#[test]
fn scenario_user_pause_before_or_during_switch_off() {
    for before in [true, false] {
        let mut r = Rig::offer();
        r.run(if before { 70_000 } else { 92_000 });
        r.command(Command::Pause);
        r.run(120_000);
        assert_eq!(r.wake(), None);
        assert_eq!(r.ctl.state, 0xfe);
        assert_eq!(r.ch.state(r.now).status, by_nova(PauseCause::UserPause));
        assert_eq!(r.times("FE").len(), 1);
        assert_eq!(r.times("FD").len(), usize::from(!before));
        r.command(Command::Resume);
        r.run(15_000);
        assert_eq!(r.times("FD").len(), 1);
        assert_eq!(r.times("FE").len(), 2);
    }
}

#[test]
fn scenario_resumed_again_or_boosted_during_switch_off() {
    for cmd in [Command::Resume, Command::Boost { duration_s: None }] {
        let mut r = Rig::switching();
        r.command(cmd);
        r.run(12_000);
        assert_eq!(r.times("FD").len(), 1);
        assert!(r.times("FE")[1] >= r.times("FD")[0] + 10_000);
    }
}

#[test]
fn scenario_update_or_option_turned_off() {
    for update in [true, false] {
        let mut r = Rig::switching();
        if update {
            r.ch.hold_for_update(r.now, 1);
        } else {
            r.ch.set_wake_options(WakeOptions::default());
        }
        r.turn();
        assert_eq!(r.times("FS").len(), 3);
        assert_eq!(r.wake(), None);
        r.run(12_000);
        assert_eq!(r.ctl.state, if update { 0xfe } else { 2 });
        assert_eq!(r.times("FD").len(), 1);
    }
}

#[test]
fn scenario_start_refused_while_disabled() {
    let mut r = Rig::switching();
    r.ctl.override_next("FE", Override::Nk(""));
    r.run(120_000);
    assert_eq!(r.ctl.state, 0xfe);
    assert_eq!(r.ch.state(r.now).status, BY_USER);
    assert_eq!(r.times("FE").len(), 2);
}

#[test]
fn scenario_short_charge_at_night_then_wait_again() {
    for mode in [Mode::Scheduled, Mode::Solar] {
        for limit in [6, 16] {
            let mut r = Rig::new(mode, 1, BOTH);
            r.ch.set_solar(charger_support::house::option_on());
            r.command(Command::SetPermanentLimit {
                limit_ma: limit * 1000,
            });
            let plug = r.now;
            r.pilot(3);
            r.run(31_000);
            assert_eq!(r.ctl.state, 3);
            assert_eq!(u32::from(r.ctl.capacity_a), limit.min(8));
            let started = r.times("FE")[0];
            assert!(started >= plug + 30_000);
            r.run(33_000);
            assert_eq!(r.ctl.state, 0xfe);
            let stop = *r.times("FS").last().unwrap();
            assert!((30_000..=32_000).contains(&(stop - started)));
            r.run(180_000);
            assert_eq!(r.times("FE").len(), 1);
        }
    }
}

#[test]
fn scenario_short_charge_no_request_or_a_slot_takes_over() {
    for slot in [false, true] {
        let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
        r.pilot(2);
        r.run(120_000);
        assert_eq!(r.ctl.state, 2);
        if slot {
            r.ch.set_wall_clock(r.now, at(0, 22, 0));
        }
        r.run(55_000);
        assert_eq!(r.ctl.state, 2);
        r.run(10_000);
        assert_eq!(r.ctl.state, 0xfe);
        r.run(30_000);
        assert_eq!(r.times("FD").len(), usize::from(slot));
    }
}

#[test]
fn scenario_no_short_charge_at_boot_or_when_disabled_or_paused() {
    for case in 0..4 {
        let mut r = Rig::new(Mode::Scheduled, if case == 0 { 3 } else { 1 }, BOTH);
        match case {
            0 => {}
            1 => r.ch.set_schedule(Schedule::default()),
            2 => r.command(Command::Pause),
            _ => r.command(Command::SetMode(Mode::Off)),
        }
        r.pilot(3);
        r.run(190_000);
        assert!(r.times("FE").is_empty());
    }
}

#[test]
fn scenario_options_off() {
    for options in [
        WakeOptions::default(),
        WakeOptions {
            wake_vehicle: false,
            ..BOTH
        },
    ] {
        let mut r = Rig::new(Mode::Scheduled, 2, options);
        r.ch.set_wall_clock(r.now, at(0, 22, 0));
        r.run(31_000);
        assert_eq!(r.times("FE").len(), 1);
        let pauses = r.times("FS").len();
        r.run(600_000);
        assert_eq!((r.times("FS").len(), r.times("FD").len()), (pauses, 0));
        assert_eq!(r.wake(), None);
    }
}

#[test]
fn scenario_try_in_mode_solar() {
    let mut r = Rig::new(Mode::Solar, 2, BOTH);
    r.house(LIGHT_W);
    r.run(60_000);
    assert_eq!(r.ctl.state, 0xfe);
    assert!(r.times("FE").is_empty());
    r.house(SUN_W);
    r.run(110_000);
    assert_eq!(r.times("FE").len(), 1);
    let pauses = r.times("FS").len();
    r.run(62_000);
    assert_eq!(r.times("FS").len(), pauses + 1);
    r.run(150_000);
    let pause = r.times("FS")[pauses];
    // A new steady surplus takes 60 s, the dwell 30 s: more than the minimum off time.
    assert!(r.times("FD")[0] >= pause + 60_000);
    assert!(r.times("FE")[1] >= r.times("FD")[0] + 10_000);

    // Clouds after a failure: the charge pauses and resumes, without a try.
    r.run(400_000);
    assert_eq!(r.times("FD").len(), 2);
    for _ in 0..5 {
        let starts = r.times("FE").len();
        r.house(LIGHT_W);
        r.run(400_000);
        assert_eq!((r.ctl.state, r.wake()), (0xfe, None));
        r.house(SUN_W);
        r.run(150_000);
        assert_eq!(r.times("FE").len(), starts + 1);
    }
    assert_eq!(r.times("FD").len(), 2);
}

#[test]
fn scenario_state_0x01_at_each_start() {
    let mut r = Rig::offer();
    let mut starts = 0;
    for _ in 0..600 {
        r.run(1_000);
        if r.times("FE").len() > starts && r.ctl.state == 2 {
            starts = r.times("FE").len();
            r.blip();
        }
    }
    assert_eq!((starts, r.times("FD").len()), (3, 2));
    assert_eq!(r.wake(), Some(VehicleWake::NoAnswer));
}

#[test]
fn scenario_vehicle_not_seen_while_the_controller_sleeps() {
    let mut r = Rig::offer();
    r.ctl.ev_flag = false;
    let pauses = r.times("FS").len();
    r.run(600_000);
    assert!(r.times("FD").is_empty());
    assert!(r.times("FS").len() <= pauses + 2);
    assert_eq!(r.ctl.state, 2);
}

#[test]
fn scenario_asked_by_the_user_after_both_tries() {
    let mut r = Rig::given_up();
    // Nothing is paused: the vehicle is not shaken, and the sentence stays.
    r.command(Command::Resume);
    r.run(120_000);
    assert_eq!(r.times("FD").len(), 2);
    assert_eq!(r.wake(), Some(VehicleWake::NoAnswer));
    r.command(Command::Pause);
    r.run(35_000);
    assert_eq!(r.wake(), None);
    r.command(Command::Resume);
    r.run(110_000);
    let (fd, fe) = (r.times("FD"), r.times("FE"));
    assert_eq!((fd.len(), fe.len()), (3, 5));
    assert!((10_000..=11_000).contains(&(fe[4] - fd[2])));
}

/// An automation that repeats Resume does not start the tries again.
#[test]
fn scenario_resume_repeated_without_a_pause() {
    let mut r = Rig::offer();
    for _ in 0..20 {
        r.run(30_000);
        let _ = r.ch.command(r.now, Command::Resume);
    }
    assert_eq!(r.times("FD").len(), 2);
    assert_eq!(r.wake(), Some(VehicleWake::NoAnswer));
}

#[test]
fn scenario_charged_then_paused_again() {
    let mut r = Rig::switching();
    r.ctl.awake_state = 3;
    r.run(15_000);
    assert_eq!((r.ctl.state, r.wake()), (3, None));
    r.end_slot();
    r.ctl.awake_state = 2;
    r.next_slot();
    r.run(280_000);
    assert_eq!(r.times("FD").len(), 3);
    assert_eq!(r.wake(), Some(VehicleWake::NoAnswer));
}

#[test]
fn scenario_full_vehicle() {
    let mut r = Rig::offer();
    r.pilot(3);
    r.run(5_000);
    r.pilot(2);
    r.run(5_000);
    r.end_slot();
    r.next_slot();
    r.run(130_000);
    assert_eq!((r.times("FE").len(), r.times("FD").len()), (2, 0));
    assert_eq!((r.ctl.state, r.wake()), (2, None));
}

#[test]
fn scenario_another_vehicle_after_the_start() {
    let mut r = Rig::offer();
    let pauses = r.times("FS").len();
    r.pilot(1);
    r.run(60_000);
    assert_eq!(r.ch.state(r.now).energy.presence, Some(false));
    r.pilot(2);
    r.run(130_000);
    assert_eq!((r.times("FS").len(), r.times("FD").len()), (pauses, 0));
}

#[test]
fn scenario_start_of_a_vehicles_own_charge_at_plug_in() {
    let mut r = Rig::new(Mode::Normal, 1, BOTH);
    r.pilot(2);
    r.run(130_000);
    for frame in ["FS", "FD", "FE"] {
        assert!(r.times(frame).is_empty(), "{frame}");
    }
}

#[test]
fn scenario_load_shedding_during_a_try() {
    let mut r = Rig::offer_in_a_house();
    r.run(72_000);
    let pauses = r.times("FS").len();
    r.house(HEAVY_W);
    // The try is held: Nova does not say that it wakes the vehicle.
    assert_eq!(r.wake(), None);
    r.run(300_000);
    assert_eq!((r.times("FE").len(), r.times("FD").len()), (1, 0));
    r.house(LIGHT_W);
    let opened = r.now;
    r.run(45_000);
    let (fd, fe) = (r.times("FD"), r.times("FE"));
    assert_eq!((fd.len(), fe.len()), (1, 2));
    assert!(fd[0] >= opened + 30_000 && fe[1] >= fd[0] + 10_000);
    assert_eq!(r.times("FS").len(), pauses);
}

/// Change `m5-overrun-signal`: the signal pauses at every stage of the first try, or before it.
#[test]
fn no_wake_during_a_pause_by_the_overrun_signal() {
    for lead_ms in [0, 5_000, 20_000, 40_000, 55_000, 100_000] {
        let mut r = Rig::new(Mode::Scheduled, 2, BOTH);
        r.house(LIGHT_W);
        r.run(30_000);
        r.overrun();
        r.run(lead_ms);
        r.ch.set_wall_clock(r.now, at(0, 22, 0));
        r.run(100_000_u64.saturating_sub(lead_ms));
        let state = r.ch.state(r.now);
        assert!(state.shedding.overrun_signal, "{lead_ms}");
        assert_eq!(
            state.closed.iter().collect::<Vec<_>>(),
            [Gate::BelowMinimum]
        );
        let frames = |r: &Rig| (r.times("FE").len(), r.times("FD").len());
        let before = frames(&r);
        assert_eq!(before.0, usize::from(lead_ms < 100_000), "{lead_ms}");
        assert_eq!(r.wake(), None, "{lead_ms}");
        r.run(300_000);
        assert_eq!(frames(&r), before, "{lead_ms}");
        assert_eq!(r.wake(), None, "{lead_ms}");

        r.next_reading_ms = r.now;
        r.signal(false);
        let off = r.now;
        r.run(150_000);
        let start = r.times("FE")[before.0];
        // The wait of 7 s for a rise filter of 0, and the resume dwell.
        assert!(
            (off + 37_000..off + 60_000).contains(&start),
            "{lead_ms}: {}",
            start - off
        );
    }
}

#[test]
fn scenario_nova_restarts_during_the_pause_of_a_try() {
    let mut r = Rig::offer();
    r.run(75_000);
    assert_eq!((r.ctl.state, r.times("FD").len()), (0xfe, 0));
    r.restart_nova();
    r.run(120_000);
    assert_eq!((r.times("FE").len(), r.times("FD").len()), (1, 0));
    assert_eq!(r.ch.state(r.now).status, BY_USER);
    r.command(Command::Resume);
    r.run(1_000);
    assert_eq!((r.ctl.state, r.times("FD").len()), (2, 0));
}

#[test]
fn scenario_controller_restarts_during_the_pause_of_a_try() {
    let mut r = Rig::offer();
    r.run(75_000);
    let boot = r.ctl.reboot(r.now, 2);
    r.ch.handle_bytes(r.now, &boot);
    r.run(45_000);
    assert_eq!(r.ctl.state, 2);
    r.end_slot();
    r.next_slot();
    r.run(5_000);
    assert_eq!((r.ctl.state, r.times("FD").len()), (2, 0));
}

#[test]
fn scenario_disabled_from_the_console() {
    for during_a_try in [true, false] {
        let mut r = if during_a_try {
            Rig::switching()
        } else {
            Rig::new(Mode::Normal, 1, BOTH)
        };
        let (pauses, starts) = (r.times("FS"), r.times("FE"));
        r.run(2_000);
        r.console("$FD");
        r.run(60_000);
        assert_eq!(r.ctl.state, 0xff);
        assert_eq!(r.ch.state(r.now).status, ChargeStatus::Disabled);
        assert_eq!(r.wake(), None);
        assert_eq!((r.times("FS"), r.times("FE")), (pauses, starts));
    }
}

/// The pilot is not read in state 0xFF, and the relay is open: Nova asks for nothing, whatever
/// the start that follows.
#[test]
fn scenario_house_load_rises_during_the_switch_off() {
    let mut r = Rig::offer_in_a_house();
    r.run(92_000);
    assert_eq!(r.ctl.state, 0xff);
    r.house(-6_700);
    r.run(12_000);
    let (fd, fe) = (r.times("FD")[0], r.times("FE")[1]);
    let set: Vec<u32> = r
        .ctl
        .log
        .iter()
        .filter(|(t, _)| (fd + 1..=fe).contains(t))
        .filter_map(|(_, s)| s.strip_prefix("SC ")?.strip_suffix(" V")?.parse().ok())
        .collect();
    assert!(!set.is_empty() && set.iter().all(|a| *a <= 10), "{set:?}");
}

/// Paused then resumed within a switch-off of 30 s: its `$FE` waits, and the shedding is still told 0.
#[test]
fn scenario_house_load_rises_after_a_pause_during_the_switch_off() {
    let mut r = Rig::offer_in_a_house();
    r.run(195_000);
    assert_eq!((r.ctl.state, r.times("FD").len()), (0xff, 2));
    r.command(Command::Pause);
    r.run(1_000);
    r.command(Command::Resume);
    r.run(1_000);
    assert_eq!((r.ctl.state, r.times("FE").len()), (0xfe, 2));
    r.house(-6_700);
    r.turn();
    let shown = r.ch.state(r.now).caps;
    let shedding = shown.iter().find(|c| c.source == CapSource::LoadShedding);
    let ma = shedding.and_then(|c| c.state.value_ma());
    assert!(ma.is_some_and(|ma| ma <= 10_500), "{ma:?}");
    r.run(35_000);
    assert!(r.times("FE")[2] >= r.times("FD")[1] + 30_000);
}

/// Every `$FD` comes too late: each try is a plain pause and start.
#[test]
fn a_runtime_that_always_stalls_sends_no_switch_off() {
    let mut r = Rig::offer();
    r.stall_ms = 120;
    r.run(300_000);
    assert!(r.times("FD").is_empty());
    assert_eq!(r.times("FE").len(), 3);
    assert_eq!(r.wake(), Some(VehicleWake::NoAnswer));
}

/// The charge did not end by the vehicle: the next start is watched like any other.
#[test]
fn scenario_charge_ended_by_a_fault_then_asleep() {
    let mut r = Rig::offer();
    r.pilot(3);
    r.run(10_000);
    r.ctl.awake_state = 2;
    let bytes = r.ctl.enter_fault(r.now, 0x06);
    r.ch.handle_bytes(r.now, &bytes);
    r.run(2_000);
    let bytes = r.ctl.recover(r.now);
    r.ch.handle_bytes(r.now, &bytes);
    r.run(10_000);
    r.end_slot();
    r.next_slot();
    r.run(105_000);
    assert_eq!(r.times("FD").len(), 1);
}

/// The relay closes 250 ms after the 0x00, and Nova does not hear of it: the pause that follows
/// starts the minimum off time all the same.
#[test]
fn scenario_local_wake_during_a_switch_off() {
    let mut r = Rig::offer_in_a_house();
    r.run(92_000);
    assert_eq!(r.ctl.state, 0xff);
    let poll = r.times("GS").last().unwrap() + 5_000;
    r.now = poll - 100;
    r.ctl.awake_state = 3;
    assert!(r.ctl.wake_locally(r.now, Cause::Button));
    r.ctl.drop_next_at = true;
    r.now = poll;
    r.turn();
    let seen = r.ch.link().snapshot().state.map(|o| o.value);
    assert_eq!(seen, Some(0x00));
    let pauses = r.times("FS").len();
    r.house(HEAVY_W);
    r.run(3_000);
    assert!(r.times("FS").len() > pauses);
    assert_eq!(r.ctl.state, 0xfe);
    let starts = r.times("FE").len();
    r.house(LIGHT_W);
    let refused = r.ch.command(r.now, Command::Resume);
    assert!(
        matches!(refused, Err(Rejected::TooSoon { .. })),
        "{refused:?}"
    );
    r.run(25_000);
    assert_eq!(r.times("FE").len(), starts);
}

#[test]
fn scenario_slot_after_a_crash_during_the_switch_off() {
    let mut r = Rig::switching();
    r.ch = charger(Mode::Scheduled, BOTH);
    r.ch.set_wall_clock(r.now, at(0, 21, 50));
    r.run(35_000);
    assert_eq!(r.ctl.state, 0xfe);
    assert_eq!(r.ch.state(r.now).status, BY_USER);
    r.ch.set_wall_clock(r.now, at(0, 22, 0));
    r.run(60_000);
    assert_eq!(r.times("FE").len(), 1);
    r.command(Command::Resume);
    r.run(1_000);
    assert_eq!((r.ctl.state, r.times("FE").len()), (2, 2));
}

#[test]
fn scenario_session_kept_during_a_try() {
    let mut r = Rig::offer();
    r.command(Command::SetSessionLimit(LimitValue::EnergyWh(10_000)));
    let session = |r: &Rig| {
        let energy = r.ch.state(r.now).energy;
        let limit = r.ch.session_limit().expect("a limit");
        (
            energy.presence,
            energy.plug_ins,
            energy.at_plug_in,
            limit.used,
        )
    };
    let before = session(&r);
    r.run(92_000);
    assert_eq!((r.ctl.state, session(&r)), (0xff, before));
    r.run(12_000);
    assert_eq!((r.ctl.state, session(&r)), (2, before));
}

#[test]
fn scenario_unplugged_during_the_switch_off() {
    let mut r = Rig::switching();
    r.ctl.awake_state = 1;
    r.run(5_000);
    let state = r.ch.state(r.now);
    assert_eq!(
        (state.vehicle_connected, state.energy.presence),
        (None, Some(true))
    );
    r.run(20_000);
    let state = r.ch.state(r.now);
    assert_eq!((r.ctl.state, state.energy.presence), (1, Some(false)));
    assert_eq!(r.wake(), None);
    r.run(120_000);
    assert_eq!(r.times("FD").len(), 1);
}

#[test]
fn scenario_no_short_charge_after_an_unexplained_stop_or_without_solar() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.ch.set_wall_clock(r.now, at(0, 22, 0));
    r.run(35_000);
    assert_eq!(r.ctl.state, 1);
    let stop = r.ctl.sleep_by_itself(r.now, Cause::Own);
    r.ch.handle_bytes(r.now, &stop);
    r.run(2_000);
    assert_eq!(r.ch.state(r.now).status, BY_USER);
    r.ch.set_wall_clock(r.now, at(1, 6, 0));
    r.run(5_000);
    let starts = r.times("FE");
    r.pilot(3);
    r.run(190_000);
    assert_eq!(r.times("FE"), starts);

    // Solar charging turned off is not a wait for the sun.
    let mut r = Rig::new(Mode::Solar, 1, BOTH);
    r.pilot(3);
    r.run(190_000);
    assert!(r.times("FE").is_empty());
}

#[test]
fn scenario_short_charge_once_per_plug_in() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    for plug_ins in 1..=2 {
        r.pilot(3);
        r.run(100_000);
        assert_eq!((r.ctl.state, r.times("FE").len()), (0xfe, plug_ins));
        r.run(120_000);
        assert_eq!(r.times("FE").len(), plug_ins);
        r.pilot(1);
        r.run(30_000);
        assert_eq!(r.ch.state(r.now).energy.presence, Some(false));
    }
}

/// Change `m5-manual-start`, D5: a short charge counts as a charge, a wait does not.
#[test]
fn scenario_normal_during_the_short_charge_or_after_it() {
    let options = WakeOptions {
        manual_start: true,
        ..BOTH
    };
    for after in [false, true] {
        let mut r = Rig::new(Mode::Scheduled, 1, options);
        r.pilot(3);
        r.run(if after { 100_000 } else { 40_000 });
        assert_eq!(r.ctl.state, if after { 0xfe } else { 3 });
        let stops = r.times("FS").len();
        r.command(Command::SetMode(Mode::Normal));
        r.run(120_000);
        assert_eq!(r.ch.start_given(), !after);
        assert_eq!(r.ctl.state, if after { 0xfe } else { 3 });
        assert_eq!(r.times("FS").len(), stops);
        assert_eq!(r.times("FE").len(), 1);
    }
}

/// Both tries failed in a slot, then Off and Normal: the car waits for a start.
fn waiting_after_the_tries() -> Rig {
    let options = WakeOptions {
        manual_start: true,
        ..BOTH
    };
    let mut r = Rig::new(Mode::Scheduled, 2, options).offered();
    r.run(280_000);
    assert_eq!(r.wake(), Some(VehicleWake::NoAnswer));
    assert_eq!(r.times("FD").len(), 2);
    r.command(Command::SetMode(Mode::Off));
    r.run(60_000);
    r.command(Command::SetMode(Mode::Normal));
    r.run(60_000);
    assert_eq!(r.ctl.state, 0xfe);
    r
}

#[test]
fn scenario_manual_start_after_the_tries() {
    for press in [false, true] {
        let mut r = waiting_after_the_tries();
        if press {
            let bytes = r.ctl.press_button(r.now, false);
            r.ch.handle_bytes(r.now, &bytes);
            r.turn();
        } else {
            r.command(Command::Resume);
        }
        assert!(r.ch.start_given(), "press {press}");
        // Resumes that start nothing give no more.
        for _ in 0..20 {
            r.run(30_000);
            let _ = r.ch.command(r.now, Command::Resume);
        }
        assert_eq!((r.ctl.state, r.times("FD").len()), (2, 4), "press {press}");
    }
}

/// Mode Normal that waits for a start is no resume: the car let go by the option gets no try.
#[test]
fn normal_without_a_start_brings_no_other_tries() {
    let mut r = waiting_after_the_tries();
    r.ch.set_wake_options(BOTH);
    r.run(200_000);
    assert_eq!((r.ctl.state, r.times("FD").len()), (2, 2));
}

#[test]
fn scenario_nova_restarts_with_a_vehicle_plugged_in() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.pilot(3);
    r.run(40_000);
    assert_eq!(r.ctl.state, 3);
    r.ch = charger(Mode::Scheduled, BOTH);
    r.ch.set_wall_clock(r.now, at(0, 19, 5));
    r.run(190_000);
    assert_eq!((r.ctl.state, r.times("FE").len()), (0xfe, 1));
}

#[test]
fn scenario_load_shedding_before_or_during_the_short_charge() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.house(HEAVY_W);
    r.pilot(3);
    r.run(190_000);
    assert!(r.times("FE").is_empty());
    // Too late for this plug-in.
    r.house(LIGHT_W);
    r.run(120_000);
    assert!(r.times("FE").is_empty());

    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.house(LIGHT_W);
    r.run(20_000);
    r.pilot(3);
    r.run(36_000);
    assert_eq!(r.ctl.state, 3);
    let pauses = r.times("FS").len();
    r.house(HEAVY_W);
    r.run(2_000);
    assert_eq!((r.ctl.state, r.times("FS").len()), (0xfe, pauses + 1));
    // The rest of the 30 s, within the 180 s.
    r.house(LIGHT_W);
    r.run(40_000);
    assert_eq!((r.ctl.state, r.times("FE").len()), (3, 2));
    r.run(30_000);
    assert_eq!((r.ctl.state, r.times("FE").len()), (0xfe, 2));
}

/// The pause was there before the vehicle, which comes to a wait for the schedule or the sun. What
/// ends the pause within the 180 s still gives the short charge.
#[test]
fn scenario_pause_from_before_the_plug_in() {
    for sun_outside in [false, true] {
        for (resume_after_ms, starts) in [(9_000, 1), (185_000, 0)] {
            let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
            r.house(LIGHT_W);
            r.ch.set_schedule(Schedule {
                sun_outside,
                ..night()
            });
            r.command(Command::Pause);
            r.access(false);
            r.run(35_000);
            r.pilot(3);
            r.run(resume_after_ms);
            assert!(r.times("FE").is_empty());
            assert_eq!(r.access(true), Some(TapEffect::Started));
            r.run(10_000);
            let state = r.ch.state(r.now);
            if starts == 1 {
                assert_eq!((r.ctl.state, r.ctl.capacity_a), (3, 8));
                assert_eq!(state.permitted_ma, 8_000);
                assert_eq!(state.vehicle_wake, Some(VehicleWake::Short));
            }
            r.run(200_000);
            assert_eq!((r.ctl.state, r.times("FE").len()), (0xfe, starts));
            assert_ne!(r.ch.state(r.now).permitted_ma, 8_000);
            assert_eq!(r.wake(), None);
        }
    }
}

/// A pause given after the plug-in ends the short charge for good.
#[test]
fn scenario_pause_after_the_plug_in() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.pilot(3);
    r.run(10_000);
    r.command(Command::Pause);
    r.run(35_000);
    r.command(Command::Resume);
    r.run(120_000);
    assert!(r.times("FE").is_empty());
}

/// An automation may repeat the mode: neither a short charge put off nor one that runs ends.
#[test]
fn scenario_same_mode_set_again() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.ch.set_solar(charger_support::house::option_on());
    r.command(Command::Pause);
    r.run(35_000);
    r.pilot(3);
    r.run(5_000);
    r.command(Command::SetMode(Mode::Scheduled));
    assert!(r.times("FE").is_empty());
    r.command(Command::Resume);
    r.run(10_000);
    assert_eq!((r.ctl.state, r.ctl.capacity_a), (3, 8));
    r.command(Command::SetMode(Mode::Scheduled));
    r.run(10_000);
    assert_eq!((r.ctl.state, r.wake()), (3, Some(VehicleWake::Short)));
    // The sun decides from here, and holds a running charge for some minutes.
    r.command(Command::SetMode(Mode::Solar));
    r.run(5_000);
    assert_eq!(r.wake(), None);
}

/// A stop from before the plug-in puts the short charge off; one during it is not shown as 8 A.
#[test]
fn scenario_unexplained_stop_before_or_during_the_short_charge() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.ch.set_wall_clock(r.now, at(0, 22, 0));
    r.run(35_000);
    let stop = r.ctl.sleep_by_itself(r.now, Cause::Own);
    r.ch.handle_bytes(r.now, &stop);
    r.run(2_000);
    r.ch.set_wall_clock(r.now, at(1, 6, 0));
    r.run(35_000);
    let starts = r.times("FE").len();
    r.pilot(3);
    r.run(9_000);
    assert_eq!(r.times("FE").len(), starts);
    r.command(Command::Resume);
    r.run(10_000);
    assert_eq!((r.ctl.state, r.ctl.capacity_a), (3, 8));
    assert_eq!(r.ch.state(r.now).permitted_ma, 8_000);
    let stop = r.ctl.sleep_by_itself(r.now, Cause::Own);
    r.ch.handle_bytes(r.now, &stop);
    r.run(2_000);
    let state = r.ch.state(r.now);
    assert_eq!((state.status, state.vehicle_wake), (BY_USER, None));
    assert_ne!(state.permitted_ma, 8_000);
}

/// `m4-rfid`: without a permission the plug-in starts nothing, and a tap gives the short charge.
#[test]
fn scenario_badge_needed_for_the_short_charge() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.access(false);
    r.pilot(3);
    r.run(60_000);
    assert!(r.times("FE").is_empty());
    assert_eq!(r.access(true), Some(TapEffect::Started));
    r.run(2_000);
    assert_eq!((r.ctl.state, r.ctl.capacity_a), (3, 8));
    r.run(32_000);
    assert!(r.ch.state(r.now).closed.iter().eq([Gate::Schedule]));
    r.run(120_000);
    assert_eq!((r.ctl.state, r.times("FE").len()), (0xfe, 1));

    // Presented too late: the permission is there, and the slot decides.
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.access(false);
    r.pilot(3);
    r.run(185_000);
    assert_eq!(r.access(true), Some(TapEffect::Started));
    r.run(60_000);
    assert!(r.times("FE").is_empty());
}

#[test]
fn scenario_stopped_by_badge_during_the_short_charge() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.access(false);
    r.pilot(3);
    r.run(10_000);
    r.access(true);
    r.run(5_000);
    assert_eq!(r.ctl.state, 3);
    assert_eq!(r.access(true), Some(TapEffect::Stopped));
    assert_eq!(r.ctl.state, 0xfe);
    // The next tap waits for the slot like any other.
    assert_eq!(r.access(true), Some(TapEffect::Started));
    r.run(100_000);
    assert_eq!((r.ctl.state, r.times("FE").len()), (0xfe, 1));
}

#[test]
fn scenario_stopped_by_badge_during_a_switch_off() {
    for pause_lost in [false, true] {
        let mut r = Rig::new(Mode::Scheduled, 2, BOTH);
        r.access(false);
        r.ch.set_wall_clock(r.now, at(0, 22, 0));
        r.run(31_000);
        assert!(r.times("FE").is_empty());
        r.access(true);
        r.run(95_000);
        assert_eq!((r.ctl.state, r.wake()), (0xff, Some(VehicleWake::Waking)));
        if pause_lost {
            // Paused by the user, with the relay open: a tap is a start, in 0xFF as in 0xFE.
            r.ctl.override_next("FS", Override::Mute);
            r.command(Command::Pause);
            assert_eq!(r.ctl.state, 0xff);
            assert_eq!(r.access(true), Some(TapEffect::Started));
            r.run(40_000);
            assert_eq!((r.ctl.state, r.times("FE").len()), (2, 2));
        } else {
            assert_eq!(r.access(true), Some(TapEffect::Stopped));
            assert_eq!((r.ctl.state, r.wake()), (0xfe, None));
            r.run(60_000);
            assert_eq!((r.ctl.state, r.times("FE").len()), (0xfe, 1));
            r.access(true);
            r.run(2_000);
            assert_eq!((r.ctl.state, r.times("FE").len()), (2, 2));
        }
        assert_eq!(r.times("FD").len(), 1);
    }
}

/// The decision in force keeps the 8 A, also while a start in progress outlives the 180 s.
#[test]
fn scenario_short_charge_that_starts_at_the_end_of_its_time() {
    for lost in [false, true] {
        let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
        r.house(HEAVY_W);
        let plug = r.now;
        r.pilot(3);
        // The gate opens in time for a start at 179 s.
        r.run(148_750);
        r.house(LIGHT_W);
        if lost {
            r.ctl.override_next("FE", Override::Mute);
        }
        r.run(60_000);
        let starts = r.times("FE");
        assert!(
            (178_000..180_000).contains(&(starts[0] - plug)),
            "{starts:?}"
        );
        assert!(starts.iter().all(|at| *at < plug + 195_000));
        assert_eq!(r.ctl.state, 0xfe);
        let currents = r.ctl.log.iter().filter(|(t, _)| *t >= plug);
        let mut currents = currents.filter_map(|(_, s)| s.strip_prefix("SC "));
        assert!(currents.all(|a| matches!(a, "6 V" | "7 V" | "8 V")));
    }
}

#[test]
fn scenario_short_charge_then_a_slot_with_the_vehicle_asleep() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.pilot(3);
    r.run(41_000);
    assert_eq!(r.ctl.state, 3);
    r.pilot(2);
    r.run(145_000);
    assert_eq!((r.ctl.state, r.times("FD").len()), (0xfe, 0));
    r.run(35_000);
    r.ch.set_wall_clock(r.now, at(0, 22, 0));
    r.run(31_000);
    r.run(105_000);
    let (fd, fe) = (r.times("FD"), r.times("FE"));
    assert_eq!((fd.len(), fe.len()), (1, 3));
    assert!((10_000..=11_000).contains(&(fe[2] - fd[0])));
}

/// The vehicle ends its short charge itself, and the slot starts within the 180 s.
#[test]
fn scenario_short_charge_ended_by_the_vehicle_before_its_slot() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.pilot(3);
    r.run(41_000);
    assert_eq!(r.ctl.state, 3);
    r.pilot(2);
    r.run(60_000);
    assert_eq!(r.ctl.state, 2);
    r.ch.set_wall_clock(r.now, at(0, 22, 0));
    let slot = r.now;
    r.run(95_000);
    assert_eq!((r.times("FE").len(), r.times("FD").len()), (1, 1));
    assert!(r.times("FD")[0] >= slot + 90_000);
}

#[test]
fn scenario_boost_replaces_the_short_charge() {
    let mut r = Rig::new(Mode::Scheduled, 1, BOTH);
    r.pilot(3);
    r.run(35_000);
    assert_eq!((r.ctl.state, r.ctl.capacity_a), (3, 8));
    r.command(Command::Boost { duration_s: None });
    r.run(60_000);
    assert_eq!((r.ctl.state, r.ctl.capacity_a), (3, 16));
    r.command(Command::StopBoost);
    r.run(100_000);
    assert_eq!((r.ctl.state, r.times("FE").len()), (0xfe, 1));
}

/// The sun is there at the end of the short charge: the charge goes on with it.
#[test]
fn short_charge_that_the_sun_takes_over() {
    let mut r = Rig::new(Mode::Solar, 1, BOTH);
    r.house(LIGHT_W);
    r.run(60_000);
    r.house(SUN_W);
    r.run(20_000);
    r.pilot(3);
    r.run(40_000);
    assert_eq!((r.ctl.state, r.ctl.capacity_a), (3, 8));
    let pauses = r.times("FS").len();
    // 30 s of short charge, then the 60 s of steady sun before a rise.
    r.run(110_000);
    assert_eq!((r.ctl.state, r.ctl.capacity_a), (3, 9));
    assert_eq!((r.times("FE").len(), r.times("FS").len()), (1, pauses));
}

/// What a user, a house and a car do while Nova waits for a slot or the sun.
#[derive(Clone, Copy, Debug)]
enum Op {
    Plug(u8),
    Pause,
    Resume,
    Off,
    On,
    Boost,
    StopBoost,
    House(i32),
    Limit(u32),
    StopByItself,
    Fault,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (1..=3u8).prop_map(Op::Plug),
        1 => Just(Op::Pause),
        2 => Just(Op::Resume),
        1 => Just(Op::Off),
        1 => Just(Op::On),
        1 => Just(Op::Boost),
        1 => Just(Op::StopBoost),
        1 => Just(Op::House(HEAVY_W)),
        2 => Just(Op::House(LIGHT_W)),
        1 => (6..=16u32).prop_map(|a| Op::Limit(a * 1_000)),
        1 => Just(Op::StopByItself),
        1 => Just(Op::Fault),
    ]
}

/// The rules of a short charge (D7), from what the test did and what the controller got.
#[derive(Default)]
struct ShortOracle {
    plugged_ms: Option<u64>,
    /// The car left then. Nova knows it after two readings, and may start in the meantime.
    left_ms: Option<u64>,
    charged_ms: u64,
    off: bool,
    paused: bool,
    stopped: bool,
    heavy: bool,
    limit_a: u8,
    /// A Boost runs or has just ended: its own starts are not judged.
    boost_until_ms: u64,
    judged: usize,
}

impl ShortOracle {
    fn judge(&mut self, r: &Rig, step_ms: u64) {
        let boost = r.now < self.boost_until_ms;
        for (at_ms, body) in &r.ctl.log[self.judged..] {
            if body != "FE" || boost {
                continue;
            }
            let plugged_ms = self.plugged_ms.expect("a start without a vehicle");
            assert!(
                self.left_ms
                    .is_none_or(|left_ms| *at_ms <= left_ms + 12_000),
                "start at {at_ms}, left at {:?}",
                self.left_ms
            );
            assert!(
                *at_ms <= plugged_ms + 195_000,
                "start at {at_ms}, plugged at {plugged_ms}"
            );
            assert!(
                !self.off && !self.paused && !self.stopped && !self.heavy,
                "start at {at_ms}"
            );
            assert!(
                r.ctl.capacity_a <= self.limit_a.min(8),
                "{} A",
                r.ctl.capacity_a
            );
        }
        self.judged = r.ctl.log.len();
        if r.ctl.state == 3 && !boost {
            self.charged_ms += step_ms;
            assert!(r.ctl.capacity_a <= 8, "{} A at {}", r.ctl.capacity_a, r.now);
            assert!(
                self.charged_ms <= 35_000,
                "charged for {} ms",
                self.charged_ms
            );
        }
    }
}

/// Who may start a charge in a slot, from what the test did and the answers it got.
#[derive(Clone, Copy, Default)]
struct Consent {
    badge: bool,
    paused: bool,
    off: bool,
    held_ms: Option<u64>,
    /// `$FD` since the last request of the user.
    switch_offs: usize,
    /// Since when the controller is in 0xFF without consent.
    left_off_ms: Option<u64>,
}

impl Consent {
    fn given(&self, now_ms: u64) -> bool {
        let held = self
            .held_ms
            .is_some_and(|from_ms| now_ms < from_ms + HOLD_MAX_MS);
        self.badge && !self.paused && !self.off && !held
    }

    fn judge(&mut self, r: &Rig, from: usize) {
        for (at_ms, body) in &r.ctl.log[from..] {
            if matches!(body.as_str(), "FD" | "FE") {
                assert!(self.given(*at_ms), "{body} at {at_ms}");
            }
            if body == "FD" {
                self.switch_offs += 1;
                assert!(self.switch_offs <= 2, "{body} at {at_ms}");
            }
        }
        if r.ctl.state == 0xff && !self.given(r.now) {
            let since_ms = *self.left_off_ms.get_or_insert(r.now);
            assert!(r.now < since_ms + 10_000, "left off at {since_ms}");
        } else {
            self.left_off_ms = None;
        }
    }
}

proptest! {
    /// Spec "The short charge passes over nothing else", "Any sequence".
    #[test]
    fn scenario_any_sequence_with_the_short_charge(
        solar in any::<bool>(),
        steps in prop::collection::vec((op(), 0..240u64), 1..16),
    ) {
        let mode = if solar { Mode::Solar } else { Mode::Scheduled };
        let mut r = Rig::new(mode, 1, WakeOptions { wake_vehicle: false, ..BOTH });
        r.house(LIGHT_W);
        r.run(5_000);
        let mut o = ShortOracle { limit_a: 16, judged: r.ctl.log.len(), ..Default::default() };
        for (op, quarters) in steps {
            let accepted = |r: &mut Rig, cmd| {
                let done = r.ch.command(r.now, cmd).is_ok();
                r.turn();
                done
            };
            // What forbids a start is noted before the turn that follows, what allows it too.
            match op {
                Op::Plug(state) => {
                    if state == 1 {
                        o.left_ms = o.left_ms.or(Some(r.now));
                        o.charged_ms = 0;
                    } else if o.plugged_ms.is_none() || o.left_ms.is_some() {
                        (o.plugged_ms, o.left_ms) = (Some(r.now), None);
                    }
                    r.pilot(state);
                }
                Op::Pause => o.paused |= accepted(&mut r, Command::Pause) && !o.off,
                Op::Resume | Op::Boost => {
                    // A refused command changes nothing.
                    let before = (o.paused, o.stopped, o.boost_until_ms);
                    (o.paused, o.stopped) = (false, false);
                    let cmd = if matches!(op, Op::Boost) {
                        o.boost_until_ms = u64::MAX;
                        Command::Boost { duration_s: None }
                    } else {
                        Command::Resume
                    };
                    if !accepted(&mut r, cmd) {
                        (o.paused, o.stopped, o.boost_until_ms) = before;
                    }
                }
                Op::Off => {
                    o.off = true;
                    o.boost_until_ms = o.boost_until_ms.min(r.now + 20_000);
                    accepted(&mut r, Command::SetMode(Mode::Off));
                }
                Op::On => {
                    if o.off {
                        // Off then on is a resume when nothing else holds the charge.
                        (o.off, o.paused, o.stopped) = (false, false, false);
                    }
                    accepted(&mut r, Command::SetMode(mode));
                }
                Op::StopBoost => {
                    o.boost_until_ms = o.boost_until_ms.min(r.now + 20_000);
                    accepted(&mut r, Command::StopBoost);
                }
                Op::House(spare_w) => {
                    o.heavy = spare_w == HEAVY_W;
                    r.house(spare_w);
                }
                Op::Limit(limit_ma) => {
                    if accepted(&mut r, Command::SetPermanentLimit { limit_ma }) {
                        o.limit_a = (limit_ma / 1_000) as u8;
                    }
                }
                Op::StopByItself if matches!(r.ctl.state, 1..=3) => {
                    let bytes = r.ctl.sleep_by_itself(r.now, Cause::Own);
                    r.ch.handle_bytes(r.now, &bytes);
                    o.stopped = true;
                    r.turn();
                }
                Op::Fault if matches!(r.ctl.state, 1..=3) => {
                    let bytes = r.ctl.enter_fault(r.now, 0x06);
                    r.ch.handle_bytes(r.now, &bytes);
                    r.run(2_000);
                    let bytes = r.ctl.recover(r.now);
                    r.ch.handle_bytes(r.now, &bytes);
                    r.turn();
                }
                Op::StopByItself | Op::Fault => {}
            }
            o.judge(&r, 0);
            for _ in 0..quarters {
                r.run(250);
                o.judge(&r, 250);
            }
        }
        prop_assert!(r.times("FD").is_empty());
    }

    /// Both options, a badge, commands, holds, restarts and lost frames, with a vehicle that never
    /// charges: nothing starts or is switched off without consent, no 0xFF stays.
    #[test]
    fn scenario_any_sequence_with_a_badge(
        stall_ms in prop_oneof![3 => Just(0u64), 1 => 0..150u64],
        steps in prop::collection::vec((0..10u8, 0..400u64), 1..24),
    ) {
        let mut r = Rig::new(Mode::Scheduled, 2, BOTH);
        r.stall_ms = stall_ms;
        r.access(false);
        r.ch.set_wall_clock(r.now, at(0, 22, 0));
        let mut m = Consent::default();
        let mut uploads = 0;
        for (op, quarters) in steps {
            let from = r.ctl.log.len();
            match op {
                0 | 1 => match r.access(true) {
                    // `from`: the frames of the tap itself are judged with what it gave.
                    Some(TapEffect::Started) => (m.badge, m.paused, m.switch_offs) = (true, false, 0),
                    Some(TapEffect::Stopped) => m.badge = false,
                    _ => {}
                },
                2 => m.paused |= r.ch.command(r.now, Command::Pause).is_ok() && !m.off,
                3 => if r.ch.command(r.now, Command::Resume).is_ok() && m.paused {
                    (m.paused, m.switch_offs) = (false, 0);
                },
                4 => {
                    let _ = r.ch.command(r.now, Command::SetMode(Mode::Off));
                    m.off = true;
                }
                5 => {
                    let _ = r.ch.command(r.now, Command::SetMode(Mode::Scheduled));
                    // Off then on is a resume only when nothing else holds the charge.
                    if m.off { (m.off, m.paused, m.switch_offs) = (false, false, 0); }
                }
                6 => {
                    // It ends by itself after its bound.
                    m.held_ms = m.held_ms.is_none().then_some(r.now);
                    uploads += 1;
                    r.ch.hold_for_update(r.now, if m.held_ms.is_some() { uploads } else { 0 });
                }
                7 => {
                    let bytes = r.ctl.reboot(r.now, 2);
                    r.ch.handle_bytes(r.now, &bytes);
                    // Forgotten: a badge must be shown again.
                    m.badge = false;
                }
                8 => r.ctl.override_next(["FS", "FE", "FD"][quarters as usize % 3], Override::Mute),
                _ => {}
            }
            r.turn();
            m.judge(&r, from);
            for _ in 0..quarters {
                let from = r.ctl.log.len();
                r.run(250);
                m.judge(&r, from);
            }
        }
    }

    /// Two switch-offs at most for a vehicle that never charges, whatever the gates do.
    #[test]
    fn scenario_two_tries_at_most_without_a_charge_or_a_request(
        steps in prop::collection::vec((0..4u8, 1..150u64), 1..10),
    ) {
        let mut r = Rig::offer_in_a_house();
        for (op, seconds) in steps {
            match op {
                0 => r.house(HEAVY_W),
                1 => r.house(LIGHT_W),
                2 if r.ctl.state == 2 => r.blip(),
                _ => {}
            }
            r.run(seconds * 1_000);
            prop_assert!(r.times("FD").len() <= 2);
        }
    }

    #[test]
    fn crash_during_a_try_never_resumes_by_itself(delay in 0..6_000u64, hint in any::<bool>(), enabled in any::<bool>()) {
        let mut r = Rig::switching();
        r.run(delay);
        let mut ch = booted(Mode::Normal);
        if hint {
            ch = ch.with_start_hint(StartHint::OwnPause, r.now);
        }
        ch.set_wake_options(WakeOptions { wake_vehicle: enabled, ..BOTH });
        r.ch = ch;
        r.run(60_000);
        prop_assert_eq!(r.times("FE").len(), 1);
        if enabled {
            prop_assert_eq!(r.ctl.state, 0xfe);
            prop_assert_eq!(r.ch.state(r.now).status, BY_USER);
            r.command(Command::Resume);
            r.run(1_000);
            prop_assert_eq!(r.ctl.state, 2);
        } else {
            prop_assert_eq!(r.ctl.state, 0xff);
            prop_assert_eq!(r.ch.state(r.now).status, ChargeStatus::Disabled);
        }
    }
}
