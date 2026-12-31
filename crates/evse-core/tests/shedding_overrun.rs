//! Scenarios of the overrun signal on the shedder alone (change `m5-overrun-signal`, tasks 2.2 and
//! 2.3). The charger and its resume rules are in `charger_overrun.rs`.
//!
//! 9,000 W at 230 V: 1,000 W of headroom is 4,347 mA. Turns every 250 ms.

mod shedding_support;

use evse_core::constraints::CapState;
use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::shedder::{Reason, SheddingState};
use evse_core::shedding::{Fallback, Settings};
use shedding_support::*;

fn settings(fallback: Fallback, rise_filter_s: u16) -> Settings {
    Settings {
        fallback,
        rise_filter_s,
        refresh_delay_s: 90,
        ..limits(9_000, 0)
    }
}

/// A run whose times count from the receipt of the signal.
struct Run {
    u: Unit,
    from: u64,
}

impl Run {
    /// The vehicle at 32 A for good, 3,000 W of house live, and the signal comes on now, with a
    /// delay of `delay_s`.
    fn on(settings: Settings, delay_s: u8) -> Run {
        let mut run = Run::before(settings, delay_s);
        run.signal(true);
        run
    }

    /// [`Run::on`] with the signal not on yet.
    fn before(settings: Settings, delay_s: u8) -> Run {
        Run::settled(settings, delay_s, 32_000, 7_360)
    }

    /// The vehicle at `ev_ma` for good, and readings of `power_w`, whose cap is in force.
    fn settled(settings: Settings, delay_s: u8, ev_ma: u32, power_w: i32) -> Run {
        let no_filter = Settings {
            rise_filter_s: 0,
            ..settings
        };
        let mut u = Unit::charging(no_filter, ev_ma);
        u.overrun_delay_s = delay_s;
        u.settle(&[(GridPower, power_w)]);
        u.settings = settings;
        u.turn();
        Run { from: u.now, u }
    }

    /// [`Run::on`] with a meter that never spoke.
    fn blind(settings: Settings, delay_s: u8) -> Run {
        let mut u = Unit::charging(settings, 32_000);
        u.overrun_delay_s = delay_s;
        u.turn();
        let from = u.now;
        let mut run = Run { u, from };
        run.signal(true);
        run
    }

    fn at(&self) -> u64 {
        self.u.now - self.from
    }

    fn signal(&mut self, on: bool) {
        self.u.signal(on);
        self.u.turn();
    }

    fn read(&mut self, power_w: i32) {
        self.u.live(GridPower, power_w);
    }

    /// To `ms`, with the same check after every turn.
    #[track_caller]
    fn all(&mut self, ms: u64, check: impl Fn(u32) -> bool) {
        let from = self.from;
        self.u.run_with(ms + from - self.u.now, |u| {
            let cap = u.cap().unwrap_or(u32::MAX);
            assert!(check(cap), "{cap} at {}", u.now - from);
        });
    }

    #[track_caller]
    fn stays(&mut self, ms: u64, cap_ma: u32) {
        self.all(ms, |cap| cap == cap_ma);
    }

    /// Readings of `power_w` every 5 s from now to `ms`.
    #[track_caller]
    fn feed(&mut self, ms: u64, power_w: i32, check: impl Fn(u32) -> bool) {
        while self.at() < ms {
            self.read(power_w);
            self.all(ms.min(self.at() + 5_000), &check);
        }
    }

    #[track_caller]
    fn is(&self, cap_ma: u32) {
        assert_eq!(self.u.cap(), Some(cap_ma), "at {}", self.at());
    }

    /// The vehicle stands still, and `$GG` says so for the whole window.
    fn stands(&mut self) {
        self.u.commanded_ma = 0;
        self.u.meter_ma = Some(0);
    }

    /// The signal paused the charge at 30 s without a live reading, and goes off at `off_ms`.
    fn paused(settings: Settings, off_ms: u64) -> Run {
        let mut run = Run::blind(settings, 15);
        run.all(30_000 - STEP_MS, |cap| cap <= 6_000);
        run.stays(off_ms, 0);
        run.signal(false);
        run.is(0);
        Run {
            from: run.u.now,
            u: run.u,
        }
    }
}

// ---- 2.2: when the signal is on ------------------------------------------------------------

/// The signal shows as the reason while every input is live.
fn shown(u: &Unit) -> bool {
    assert_eq!(u.status().state, SheddingState::Active);
    u.status().overrun_signal
}

#[test]
fn scenario_source_that_dies_with_the_signal_on() {
    let mut run = Run::on(settings(Fallback::Min, 0), 15);
    let keep_live = |run: &mut Run, ms: u64| run.feed(ms, 7_360, |_| true);
    keep_live(&mut run, 899_000);
    assert!(shown(&run.u));
    // To the millisecond: on when its message is 900 s old, off 1 ms later.
    for (at, on) in [(899_999, true), (900_000, true), (900_001, false)] {
        run.u.now = run.from + at;
        run.u.turn();
        assert_eq!(shown(&run.u), on, "at {at}");
    }
}

#[test]
fn scenario_source_that_sends_with_each_meter_message() {
    let mut run = Run::on(settings(Fallback::Min, 0), 15);
    for _ in 0..120 {
        for _ in 0..6 {
            run.read(7_360);
            run.u.run_with(5_000, |u| assert!(shown(u)));
        }
        run.signal(true);
    }
    assert_eq!(run.at(), 3_600_000);
    run.is(6_000);
}

#[test]
fn scenario_source_unavailable() {
    for error in [
        PayloadError::NotANumber,
        PayloadError::Unavailable,
        PayloadError::TooLong,
        PayloadError::OutOfRange,
    ] {
        let mut run = Run::on(settings(Fallback::Min, 0), 15);
        assert!(shown(&run.u));
        let reading = RawReading::live(Err(error), run.u.now);
        run.u.cells[GridOverrun.index()] = Some(reading);
        run.u.turn();
        assert!(!shown(&run.u));
        run.all(60_000, |cap| cap > 6_000);
    }
}

/// S6: only the thousandths of 1 are on.
#[test]
fn any_other_value_is_not_on() {
    for value in [0, 1, 999, 1_001, -1_000, i32::MAX, i32::MIN] {
        let mut run = Run::before(settings(Fallback::Min, 0), 15);
        run.u.put(GridOverrun, value);
        run.all(60_000, |cap| cap > 6_000);
    }
}

/// S6: a retained message changes nothing, neither off nor on.
#[test]
fn a_retained_message_never_changes_the_signal() {
    let mut run = Run::before(settings(Fallback::Min, 0), 15);
    run.u.retained(GridOverrun, 1_000);
    assert!(!shown(&run.u));
    run.all(60_000, |cap| cap > 6_000);

    let mut run = Run::on(settings(Fallback::Min, 0), 15);
    run.u.retained(GridOverrun, 0);
    assert!(shown(&run.u));
    run.all(14_750, |cap| cap > 6_000);
    run.stays(20_000, 6_000);
}

/// S6: a store of the settings ends it, even if the source speaks again before the next turn.
#[test]
fn a_new_revision_ends_the_signal() {
    let mut run = Run::on(settings(Fallback::Min, 0), 15);
    run.all(10_000, |cap| cap > 6_000);
    run.u.rev += 1;
    run.u.cells = [None; Quantity::COUNT];
    run.u.turn();
    assert!(!run.u.status().overrun_signal);
    run.stays(60_000, 6_000); // The fallback, never a pause.
    assert_eq!(run.u.reason(), Some(Reason::WaitingReadings));

    // The delay counts from the new message.
    let mut run = Run::on(settings(Fallback::Min, 0), 15);
    run.all(10_000, |cap| cap > 6_000);
    run.u.rev += 1;
    run.u.signal(true);
    run.all(39_750, |cap| cap <= 6_000 && cap > 0);
    run.stays(45_000, 0);
}

/// S8: silence of the signal is no fallback, and neither is an error of it.
#[test]
fn scenario_signal_never_received() {
    let drive = |error: bool| {
        let mut run = Run::before(settings(Fallback::Stop, 20), 15);
        let mut seen = Vec::new();
        for (i, power_w) in [7_360, 9_500, 7_000, 12_000, 3_000, 8_900]
            .into_iter()
            .cycle()
            .take(40)
            .enumerate()
        {
            if error && i % 3 == 0 {
                run.u.error(GridOverrun);
            }
            run.read(power_w);
            run.u.run_with(5_000, |u| {
                assert_eq!(u.status().state, SheddingState::Active);
                seen.push((u.state(), u.status()));
            });
        }
        seen
    };
    assert_eq!(drive(false), drive(true));
}

#[test]
fn scenario_load_shedding_off() {
    let mut run = Run::before(settings(Fallback::Min, 0), 15);
    run.u.settings.enabled = false;
    run.signal(true);
    run.u.run_with(20_000, |u| {
        assert_eq!(u.state(), CapState::Absent);
        assert!(!u.status().overrun_signal);
    });
    // Enabled with the signal on for 20 s: the delay starts now.
    run.u.settings = settings(Fallback::Min, 0);
    run.u.turn();
    run.from = run.u.now;
    run.feed(14_750, 7_360, |cap| cap > 6_000);
    run.stays(20_000, 6_000);
    // Disabled again: nothing is left of it.
    run.u.settings = Settings::DISABLED;
    run.u.turn();
    assert_eq!(run.u.state(), CapState::Absent);
    assert!(!run.u.status().overrun_signal);
}

/// A pause by the signal does not outlive the option.
#[test]
fn load_shedding_off_ends_the_pause() {
    let mut run = Run::blind(settings(Fallback::Min, 60), 15);
    run.all(40_000, |cap| cap <= 6_000);
    run.is(0);
    run.u.settings.enabled = false;
    run.u.turn();
    assert_eq!(run.u.state(), CapState::Absent);
    run.u.settings.enabled = true;
    run.u.turn();
    run.all(69_750, |cap| cap == 6_000);
    run.stays(75_000, 0);
}

// ---- 2.3: step 1 ---------------------------------------------------------------------------

#[test]
fn scenario_meter_behind_the_signal() {
    for delay_s in [10, 15, 60] {
        let mut run = Run::on(settings(Fallback::Min, 0), delay_s);
        let delay_ms = u64::from(delay_s) * 1_000;
        run.all(delay_ms - STEP_MS, |cap| cap > 32_000);
        run.stays((2 * delay_ms).min(80_000), 6_000);
    }
}

#[test]
fn scenario_reading_over_the_limit_before_the_delay() {
    let mut run = Run::on(settings(Fallback::Min, 60), 15);
    run.all(12_000, |cap| cap > 32_000);
    // 18 A over.
    run.read(13_140);
    run.is(14_000);
    run.stays(24_000, 14_000);
    run.signal(false);
    run.is(14_000);
    run.stays(60_000, 14_000);
}

#[test]
fn scenario_readings_over_the_limit_again_and_again() {
    for delay_s in [10, 15] {
        let mut run = Run::on(settings(Fallback::Min, 0), delay_s);
        // The first one over the limit comes at 5 s: one restart, and no other.
        let end_ms = 5_000 + u64::from(delay_s) * 1_000;
        for _ in 0..(end_ms / 5_000) {
            run.u.run_with(5_000 - STEP_MS, Unit::follow);
            let before = run.u.cap().unwrap().min(32_000);
            assert!(before > 6_000, "{before} at {}", run.at());
            run.u.run(STEP_MS);
            if run.at() < end_ms {
                run.read(9_100);
                assert!(before - run.u.cap().unwrap() <= 1_000);
            }
        }
        assert_eq!(run.at(), end_ms);
        run.is(6_000);
    }
}

#[test]
fn scenario_first_reading_barely_over_the_limit() {
    for (delay_s, end_ms) in [(10, 19_000), (15, 29_000), (60, 119_000)] {
        let mut run = Run::on(settings(Fallback::Min, 0), delay_s);
        // 1 s before the end of the delay.
        run.all(u64::from(delay_s) * 1_000 - 1_000, |cap| cap > 6_000);
        run.read(9_100);
        run.all(end_ms - STEP_MS, |cap| cap > 6_000);
        run.stays(end_ms + 5_000, 6_000);
    }
}

#[test]
fn scenario_reading_measured_before_the_overrun() {
    let mut run = Run::on(settings(Fallback::Min, 0), 15);
    run.all(3_000, |cap| cap > 6_000);
    run.read(7_360);
    run.all(14_750, |cap| cap > 6_000);
    run.stays(16_000, 6_000);
}

/// D3: "with the signal or after it", by the receipt times and not by the turn that reads them.
#[test]
fn a_reading_received_before_the_signal_does_not_restart_the_delay() {
    for received_before_ms in [100, 0] {
        // A later one is the first one, unless the reading came with the signal or after it.
        let restarts = received_before_ms > 0;
        let mut run = Run::before(settings(Fallback::Min, 0), 15);
        run.from = run.u.now + 200;
        run.u.now = run.from - received_before_ms;
        run.u.put(GridPower, 9_100);
        run.u.now = run.from;
        run.signal(true);
        run.all(10_000, |cap| cap > 6_000);
        run.read(9_100);
        run.all(14_750, |cap| cap > 6_000);
        run.all(24_750, |cap| (cap > 6_000) == restarts);
        run.stays(30_000, 6_000);
    }
}

/// An over-limit reading received before the end of the delay but read with it still counts, one
/// received at the end does not.
#[test]
fn a_reading_received_at_the_end_of_the_delay_comes_too_late() {
    for (received_at, restarts) in [(14_999, true), (15_000, false)] {
        let mut run = Run::on(settings(Fallback::Min, 0), 15);
        run.all(14_750, |cap| cap > 6_000);
        run.u.now = run.from + received_at;
        run.u.put(GridPower, 9_100);
        run.u.now = run.from + 15_000;
        run.u.turn();
        assert_eq!(run.u.cap().unwrap() > 6_000, restarts);
    }
}

/// The current limits of three phases restart the delay like the power limit, one of them is enough.
#[test]
fn three_phases_follow_the_same_steps() {
    let phases = [GridCurrentL1, GridCurrentL2, GridCurrentL3];
    for over in [None, Some(GridCurrentL2)] {
        let limits = Settings {
            refresh_delay_s: 90,
            ..limits(0, 40_000)
        };
        let mut u = Unit::charging(limits, 16_000);
        u.phases = 3;
        u.settle(&phases.map(|q| (q, 20_000)));
        let mut run = Run { from: u.now, u };
        run.signal(true);
        run.all(5_000, |cap| cap > 16_000);
        for q in phases {
            run.u.put(q, if over == Some(q) { 40_100 } else { 20_000 });
        }
        run.u.turn();
        let end_ms = if over.is_some() { 20_000 } else { 15_000 };
        run.all(end_ms - STEP_MS, |cap| cap > 6_000);
        // Two phases live are not every needed input.
        run.stays(60_000, 6_000);
        for q in [GridCurrentL1, GridCurrentL2] {
            run.u.put(q, 10_000);
        }
        run.u.turn();
        run.stays(95_000, 6_000);
        run.stays(100_000, 0);
    }
}

/// The dynamic limit is the one a reading is compared with.
#[test]
fn a_reading_over_the_dynamic_limit_restarts_the_delay() {
    for (dynamic_w, end_ms) in [(8_000, 19_000), (9_500, 15_000)] {
        let mut run = Run::before(settings(Fallback::Min, 0), 15);
        run.u.retained(GridPowerLimit, dynamic_w);
        run.signal(true);
        run.all(4_000, |cap| cap > 6_000);
        run.read(8_100);
        run.all(end_ms - STEP_MS, |cap| cap > 6_000);
        run.stays(end_ms + 5_000, 6_000);
    }
}

// ---- 2.3: step 2 ---------------------------------------------------------------------------

#[test]
fn scenario_stuck_signal_with_good_readings() {
    for delay_s in [10, 15, 60] {
        let mut run = Run::on(settings(Fallback::Min, 0), delay_s);
        let delay_ms = u64::from(delay_s) * 1_000;
        run.feed(delay_ms - STEP_MS, 7_360, |cap| cap > 6_000);
        for _ in 0..4 {
            run.signal(true);
            run.feed(run.at() + 895_000, 4_380, |cap| cap == 6_000);
        }
    }
}

#[test]
fn scenario_no_live_reading_at_all() {
    for delay_s in [10, 15, 60] {
        let mut run = Run::blind(settings(Fallback::Min, 0), delay_s);
        let end_ms = 2_000 * u64::from(delay_s);
        run.stays(end_ms - STEP_MS, 6_000);
        run.stays(end_ms + 60_000, 0);
    }
}

#[test]
fn scenario_signal_without_a_meter() {
    let mut run = Run::blind(settings(Fallback::Min, 0), 15);
    run.u.configured = 0;
    run.from = run.u.now;
    run.signal(true);
    run.u.run_with(29_750, |u| {
        assert_eq!(u.cap(), Some(6_000));
        assert_eq!(u.reason(), Some(Reason::NoSource));
        assert!(!u.status().overrun_signal);
    });
    run.stays(35_000, 0);
    assert!(run.u.status().overrun_signal);
}

#[test]
fn scenario_meter_silent_after_a_reading_measured_before_the_overrun() {
    let mut run = Run::on(settings(Fallback::Min, 0), 15);
    run.all(3_000, |cap| cap > 6_000);
    run.read(7_360);
    run.all(14_750, |cap| cap > 6_000);
    run.stays(93_000, 6_000);
    run.stays(100_000, 0);
}

#[test]
fn an_unreadable_meter_after_the_second_delay_pauses_at_once() {
    let mut run = Run::on(settings(Fallback::Min, 0), 15);
    run.feed(29_750, 7_360, |cap| cap >= 6_000);
    run.u.error(GridPower);
    run.is(6_000);
    run.stays(30_000, 0);
}

#[test]
fn scenario_meter_lost_then_back_during_the_pause() {
    let mut run = Run::on(settings(Fallback::Min, 60), 15);
    run.all(90_000, |cap| cap >= 6_000);
    run.stays(100_000, 0);
    run.stands();
    run.feed(150_000, 1_000, |cap| cap == 0);
    assert!(shown(&run.u));
    run.signal(false);
    run.from = run.u.now;
    run.feed(59_750, 1_000, |cap| cap == 0);
    run.stays(60_000, 6_000);
}

// ---- 2.3: no rise --------------------------------------------------------------------------

/// The vehicle at 10 A of a cap of 10,000 mA.
fn at_10_a() -> Run {
    let run = Run::settled(settings(Fallback::Min, 0), 15, 10_000, 9_000);
    run.is(10_000);
    run
}

#[test]
fn scenario_room_shown_while_the_signal_is_on() {
    let mut run = at_10_a();
    run.signal(true);
    run.feed(14_750, 6_700, |cap| cap == 10_000);
}

#[test]
fn scenario_room_and_signal_in_the_same_turn() {
    // Room confirmed over the hold time: the next reading would raise the cap.
    let raising = |signal: bool| {
        let mut run = at_10_a();
        run.feed(5_000, 6_700, |cap| cap == 10_000);
        run.u.put(GridPower, 6_700);
        run.u.run(STEP_MS);
        run.u.run(4_750);
        if signal {
            run.u.signal(true);
        }
        run.read(6_700);
        run.u.cap()
    };
    assert_eq!(raising(false), Some(20_000));
    assert_eq!(raising(true), Some(10_000));
}

/// The same after a stop: the restart waits for the end of the signal, and is one at 6 A.
#[test]
fn the_end_of_a_stop_and_the_signal_in_the_same_turn() {
    for (signal, caps) in [(false, [16_000, 16_000]), (true, [0, 6_000])] {
        let mut u = Unit::new(settings(Fallback::Stop, 60), 0);
        u.live(GridPower, 5_320);
        u.run(5_000);
        assert_eq!(u.cap(), Some(0));
        if signal {
            u.signal(true);
        }
        u.live(GridPower, 5_320);
        assert_eq!(u.cap(), Some(caps[0]));
        u.run(5_000);
        assert_eq!(u.cap(), Some(caps[0]));
        u.signal(false);
        u.turn();
        assert_eq!(u.cap(), Some(caps[1]));
    }
}

/// Turns so late that the window of the rise filter is empty at each of them.
#[test]
fn late_turns_gather_no_rise_behind_the_signal() {
    let mut run = at_10_a();
    run.u.overrun_delay_s = 60;
    run.signal(true);
    for _ in 0..5 {
        run.u.now += 10_000;
        run.u.hear();
        // Room for 20 A even if the vehicle draws nothing: unknown between two turns.
        run.read(4_400);
        run.is(10_000);
    }
    run.u.now += 100;
    run.signal(false);
    run.is(10_000);
}

/// The first turn keeps the cap of the turn before, the one of a retained reading included.
#[test]
fn the_live_reading_that_replaces_a_retained_one_raises_nothing() {
    let mut run = Run::before(settings(Fallback::Min, 0), 15);
    run.u.retained(GridPower, 12_000);
    let low = run.u.cap().unwrap();
    assert!((6_000..32_000).contains(&low));
    run.u.signal(true);
    run.read(7_360);
    run.stays(14_750, low);
}

#[test]
fn a_change_of_the_settings_raises_nothing() {
    let mut run = Run::on(settings(Fallback::Stop, 60), 15);
    run.stands();
    run.all(100_000, |cap| cap <= 40_000);
    run.is(0);
    run.u.settings.fallback = Fallback::Min;
    run.u.settings.rise_filter_s = 0;
    run.u.settings.power_limit_w = 20_000;
    run.stays(110_000, 0);
    // Before step 2 too: no pause by the signal, but no rise either.
    let mut run = Run::blind(settings(Fallback::Stop, 60), 15);
    run.stays(5_000, 0);
    run.u.settings.fallback = Fallback::Min;
    run.stays(20_000, 0);
    assert!(run.u.status().overrun_signal);
    run.signal(false);
    run.is(6_000);
}

#[test]
fn scenario_meter_back_while_the_signal_is_on() {
    let mut run = Run::blind(settings(Fallback::Stop, 0), 15);
    run.stands();
    run.feed(120_000, 5_320, |cap| cap == 0);
}

#[test]
fn scenario_measurements_stored_during_a_pause_by_the_signal() {
    let mut run = Run::blind(settings(Fallback::Min, 60), 15);
    run.all(40_000, |cap| cap <= 6_000);
    run.u.rev += 1;
    run.u.cells = [None; Quantity::COUNT];
    run.u.turn();
    run.from = run.u.now;
    run.is(0);
    run.stays(59_750, 0);
    run.stays(200_000, 6_000);
    assert_eq!(run.u.reason(), Some(Reason::WaitingReadings));
    assert!(!run.u.status().overrun_signal);
}

// ---- 2.3: after the signal -----------------------------------------------------------------

/// The cap after a pause that ended at 0, with readings of 20 A of room since before.
#[test]
fn scenario_signal_goes_off_after_a_pause() {
    // The second time is the filter's, 40 s at least.
    for (rise_filter_s, wait_ms, ease_ms) in [
        (60, 60_000, 60_000),
        (0, 7_000, 40_000),
        (30, 30_000, 40_000),
        (300, 300_000, 300_000),
    ] {
        for fallback in [Fallback::Min, Fallback::Stop] {
            let mut run = Run::blind(settings(fallback, rise_filter_s), 15);
            run.all(30_000, |cap| cap <= 6_000);
            run.stands();
            run.feed(60_000, 4_400, |cap| cap == 0);
            run.signal(false);
            run.from = run.u.now;
            run.feed(wait_ms - STEP_MS, 4_400, |cap| cap == 0);
            assert!(shown(&run.u));
            run.stays(wait_ms, 6_000);
            assert!(!shown(&run.u));
            // From 6 A, the filter again, and then the room of 20 A.
            let end_ms = wait_ms + ease_ms;
            run.feed(end_ms - STEP_MS, 4_400, |cap| cap == 6_000);
            run.feed(end_ms + ease_ms + 10_000, 4_400, |cap| {
                cap == 6_000 || cap == 20_000
            });
            run.is(20_000);
        }
    }
}

#[test]
fn scenario_signal_goes_off_with_the_meter_lost() {
    for (rise_filter_s, wait_ms) in [(60, 60_000), (0, 7_000)] {
        let mut run = Run::paused(settings(Fallback::Min, rise_filter_s), 40_000);
        run.stays(wait_ms - STEP_MS, 0);
        assert!(run.u.status().overrun_signal);
        run.stays(wait_ms + 200_000, 6_000);
        // The fallback `stop` goes on pausing by itself, and says so.
        let mut run = Run::paused(settings(Fallback::Stop, rise_filter_s), 40_000);
        run.stays(wait_ms + 200_000, 0);
        assert!(!run.u.status().overrun_signal);
    }
}

/// The fallback `stop` paused already: step 2 counts all the same, so the wait follows.
#[test]
fn scenario_meter_back_from_the_fallback_stop() {
    // Back before step 2: that stop is over, 6 A in the turn of the end, then the filter.
    let mut run = Run::blind(settings(Fallback::Stop, 60), 15);
    run.stands();
    run.stays(20_000, 0);
    run.feed(50_000, 5_320, |cap| cap == 0);
    run.signal(false);
    run.is(6_000);
    run.from = run.u.now;
    run.feed(59_750, 5_320, |cap| cap == 6_000);
    run.feed(90_000, 5_320, |cap| cap == 6_000 || cap == 16_000);
    run.is(16_000);
    // Back after it: the wait first.
    let mut run = Run::blind(settings(Fallback::Stop, 60), 15);
    run.stands();
    run.stays(31_000, 0);
    run.feed(50_000, 5_320, |cap| cap == 0);
    run.signal(false);
    run.from = run.u.now;
    run.feed(59_750, 5_320, |cap| cap == 0);
    run.stays(60_000, 6_000);
}

#[test]
fn scenario_signal_back_during_the_wait() {
    let mut run = Run::paused(settings(Fallback::Min, 60), 40_000);
    run.stays(40_000, 0);
    run.signal(true);
    run.stays(60_000, 0);
    run.signal(false);
    run.stays(119_750, 0);
    run.stays(125_000, 6_000);
}

/// Shorter than the delay, it leaves the end of the wait where it was, or ends it at its own end.
#[test]
fn a_short_signal_during_the_wait_does_not_start_it_again() {
    for (on_ms, off_ms, end_ms) in [
        (40_000, 54_750, 60_000),
        (50_000, 64_750, 64_750),
        (59_750, 65_000, 65_000),
    ] {
        let mut run = Run::paused(settings(Fallback::Min, 60), 40_000);
        run.stays(on_ms, 0);
        run.signal(true);
        run.stays(off_ms, 0);
        run.u.signal(false);
        if off_ms < end_ms {
            run.stays(end_ms - STEP_MS, 0);
            run.stays(end_ms, 6_000);
        } else {
            run.u.turn();
            run.is(6_000);
        }
        run.stays(end_ms + 30_000, 6_000);
    }
}

/// The delay of a signal that comes back counts from its receipt, even if a reading over the limit
/// comes after it.
#[test]
fn a_reading_over_the_limit_does_not_put_off_the_next_wait() {
    let mut run = Run::paused(settings(Fallback::Min, 60), 40_000);
    run.stands();
    run.stays(20_000, 0);
    run.signal(true);
    run.stays(28_000, 0);
    // One reading after a silence: the meter is not live yet.
    run.read(9_100);
    run.stays(37_000, 0);
    run.signal(false);
    run.feed(96_750, 1_000, |cap| cap == 0);
    run.stays(97_000, 6_000);
}

/// A signal that ended before step 1 leaves nothing to a stop that begins after it.
#[test]
fn a_stop_after_a_short_signal_restarts_as_without_it() {
    let mut run = Run::settled(settings(Fallback::Min, 60), 15, 10_000, 9_000);
    run.signal(true);
    run.stays(10_000, 10_000);
    run.signal(false);
    run.stays(11_000, 10_000);
    run.read(10_380);
    run.is(4_000);
    run.stays(20_000, 4_000);
    run.read(9_000);
    run.is(10_000);
}

/// How long the cap is at 6 A in the 3 h after a signal of 20 s, in a house that is over the limit
/// for the last 10 s of each `interval_ms`.
fn time_at_6_a(rise_filter_s: u16, interval_ms: u64, signal: bool) -> u64 {
    let mut run = Run::settled(settings(Fallback::Min, rise_filter_s), 15, 10_000, 2_300);
    run.signal(signal);
    run.feed(20_000, 2_300, |_| true);
    run.signal(false);
    run.from = run.u.now;
    let mut held_ms = 0;
    while run.at() < 3 * 3_600_000 {
        // The car draws what it may, 10 A at most.
        let cap = run.u.cap().unwrap();
        let ev_ma = if cap < 6_000 { 0 } else { cap.min(10_000) };
        run.u.commanded_ma = ev_ma;
        run.u.meter_ma = Some(ev_ma as i32);
        let over = run.at() % interval_ms >= interval_ms - 10_000;
        let house_w = if over { 9_500 } else { 0 };
        run.read(house_w + ev_ma as i32 * 230 / 1_000);
        run.u.run_with(5_000, |u| {
            held_ms += if u.cap() == Some(6_000) { STEP_MS } else { 0 };
        });
    }
    held_ms
}

/// Stops that follow each other faster than the rise filter do not keep the 6 A of one signal.
#[test]
fn scenario_stops_again_and_again_after_one_signal() {
    for (filter_s, interval_ms) in [(60, 50_000), (300, 200_000), (900, 600_000), (0, 30_000)] {
        let with = time_at_6_a(filter_s, interval_ms, true);
        let without = time_at_6_a(filter_s, interval_ms, false);
        println!("{filter_s} s, {interval_ms} ms: {with} ms at 6 A, {without} ms without");
        assert_eq!(without, 0);
        // The filter time after the signal, then the one after the first restart.
        let bound = 2 * u64::from(filter_s).max(40) * 1_000;
        assert!((1..=bound).contains(&with), "{with} > {bound}");
    }
}

/// A new signal during such a later stop counts like any other: its restart is held again.
#[test]
fn a_new_signal_during_a_later_stop_holds_its_restart() {
    for (signal, end_ms) in [(false, 47_000), (true, 70_000)] {
        let mut run = Run::paused(settings(Fallback::Min, 0), 40_000);
        run.stands();
        run.feed(6_750, 1_000, |cap| cap == 0);
        run.stays(7_000, 6_000);
        run.stays(10_000, 6_000);
        run.read(9_500);
        run.stays(15_000, 0);
        run.signal(signal);
        run.stays(20_000, 0);
        run.signal(false);
        run.stays(30_000, 0);
        run.read(1_000);
        run.is(6_000);
        run.feed(end_ms - STEP_MS, 1_000, |cap| cap == 6_000);
        run.feed(end_ms + 20_000, 1_000, |cap| cap >= 6_000);
        assert!(run.u.cap().unwrap() > 30_000);
    }
}

/// Neither does a signal from before load shedding was disabled.
#[test]
fn load_shedding_off_ends_the_restart_at_6_a() {
    let mut run = Run::paused(settings(Fallback::Min, 60), 40_000);
    run.stands();
    run.feed(59_750, 1_000, |cap| cap == 0);
    run.stays(60_000, 6_000);
    run.u.settings.enabled = false;
    run.u.turn();
    run.u.settings.enabled = true;
    run.u.settle(&[(GridPower, 1_000)]);
    run.read(10_380);
    assert!(run.u.cap().unwrap() < 6_000);
    run.stays(run.at() + 2_000, 0);
    run.read(6_700);
    run.is(10_000);
}

/// The pause comes from a retained reading, with the cap in force above 6 A.
#[test]
fn a_retained_pause_under_the_signal_restarts_at_6_a_too() {
    for (signal, cap_ma) in [(true, 6_000), (false, 10_000)] {
        let mut run = Run::settled(settings(Fallback::Min, 60), 15, 10_000, 9_000);
        run.signal(signal);
        run.u.retained(GridPower, 10_380);
        run.all(5_000, |cap| cap == 4_000);
        run.signal(false);
        run.read(9_000);
        run.is(cap_ma);
    }
}

/// The settings are stored after step 1: a late reading, or the fallback `stop`, then pauses.
#[test]
fn a_store_after_step_1_keeps_the_restart_at_6_a() {
    let mut run = Run::on(settings(Fallback::Stop, 60), 15);
    run.all(15_000, |_| true);
    run.u.rev += 1;
    run.u.cells = Default::default();
    run.stands();
    run.stays(18_000, 0);
    run.read(1_000);
    run.stays(23_000, 0);
    run.read(1_000);
    run.is(6_000);
    run.feed(82_750, 1_000, |cap| cap == 6_000);
}

#[test]
fn scenario_one_meter_gap_then_a_signal_that_repeats() {
    let mut run = Run::blind(settings(Fallback::Min, 60), 15);
    run.stands();
    run.all(31_000, |cap| cap <= 6_000);
    run.feed(50_000, 1_000, |cap| cap == 0);
    run.signal(false);
    run.from = run.u.now;
    run.feed(40_000, 1_000, |cap| cap == 0);
    run.signal(true);
    run.feed(60_000, 1_000, |cap| cap == 0);
    run.signal(false);
    run.is(6_000);
    for n in 1..30 {
        run.feed(n * 60_000 + 40_000, 1_000, |cap| cap == 6_000);
        run.signal(true);
        run.feed((n + 1) * 60_000, 1_000, |cap| cap == 6_000);
        run.signal(false);
    }
}

#[test]
fn scenario_short_signals_during_the_wait() {
    let mut run = Run::paused(settings(Fallback::Min, 60), 40_000);
    for n in 0..60 {
        let cap = if n < 6 { 0 } else { 6_000 };
        run.stays(n * 10_000 + 5_000, cap);
        run.signal(true);
        run.stays(n * 10_000 + 9_750, cap);
        run.u.signal(false);
        run.u.run(STEP_MS);
        run.is(if n < 5 { 0 } else { 6_000 });
    }
}

#[test]
fn scenario_stop_by_the_readings_signal_that_had_not_acted() {
    let mut run = Run::settled(settings(Fallback::Min, 60), 15, 10_000, 9_000);
    run.signal(true);
    run.all(3_000, |cap| cap >= 10_000);
    run.read(10_380);
    run.is(4_000);
    run.stays(8_000, 4_000);
    run.read(9_000);
    run.stays(12_000, 4_000);
    run.signal(false);
    run.is(6_000);
    run.feed(71_750, 9_000, |cap| cap == 6_000);
    run.feed(90_000, 9_000, |cap| cap == 6_000 || cap == 10_000);
    run.is(10_000);
}

#[test]
fn scenario_stop_by_the_readings_signal_that_had_acted() {
    let mut run = Run::settled(settings(Fallback::Min, 60), 15, 10_000, 9_000);
    run.signal(true);
    run.all(14_750, |cap| cap > 6_000);
    run.stays(25_000, 6_000);
    run.read(10_380);
    run.is(4_000);
    run.stays(30_000, 4_000);
    run.feed(40_000, 9_000, |cap| cap == 4_000);
    run.signal(false);
    run.is(6_000);
    run.feed(99_750, 9_000, |cap| cap == 6_000);
    run.feed(120_000, 9_000, |cap| cap == 6_000 || cap == 10_000);
    run.is(10_000);
    // A later stop without the signal ends as before this input: at the computed cap.
    run.read(10_380);
    run.is(4_000);
    run.stays(run.at() + 2_000, 4_000);
    run.read(9_000);
    run.is(10_000);
}

/// S9, a case that the design left open: a stop by the readings that begins right after the wait.
/// It restarts at 6 A too, because the filter time after the wait is not over.
#[test]
fn a_stop_right_after_the_wait_restarts_at_6_a() {
    let mut run = Run::paused(settings(Fallback::Min, 60), 40_000);
    run.stands();
    run.feed(59_750, 1_000, |cap| cap == 0);
    run.stays(60_000, 6_000);
    run.stays(70_000, 6_000);
    run.read(8_500);
    run.is(2_173);
    run.stays(80_000, 2_173);
    run.read(1_000);
    run.is(6_000);
    run.feed(139_750, 1_000, |cap| cap == 6_000);
}

/// No rise is gathered behind the ceiling: after the wait a whole filter time runs.
#[test]
fn nothing_is_gathered_during_the_wait() {
    let mut run = Run::paused(settings(Fallback::Min, 60), 40_000);
    run.stands();
    run.feed(59_750, 1_000, |cap| cap == 0);
    run.stays(60_000, 6_000);
    run.feed(119_750, 1_000, |cap| cap == 6_000);
    run.feed(140_000, 1_000, |cap| cap == 6_000 || cap > 30_000);
    assert!(run.u.cap().unwrap() > 30_000);
}

/// A retained reading still lowers during the wait, and after it.
#[test]
fn a_retained_reading_goes_on_lowering() {
    let mut run = Run::paused(settings(Fallback::Min, 60), 40_000);
    run.u.retained(GridPower, 16_360);
    let low = run.u.shed.cap();
    assert_eq!(low.value_ma(), Some(0));
    run.stands();
    run.stays(59_750, 0);
    run.u.run(STEP_MS);
    let after = run.u.cap().unwrap();
    assert!(after < 6_000, "{after}");
}

#[test]
fn scenario_signal_that_flickers() {
    let mut run = at_10_a();
    for n in 0..60 {
        run.signal(true);
        run.feed(n * 10_000 + 5_000, 1_000, |cap| cap == 10_000);
        run.signal(false);
        run.feed(n * 10_000 + 10_000, 1_000, |cap| cap == 10_000);
    }
}

/// D7: the reason to show.
#[test]
fn the_signal_is_the_reason_only_while_it_lowers_the_fallback() {
    // `min`: from the pause until the end of its wait.
    let mut run = Run::blind(settings(Fallback::Min, 60), 15);
    run.u
        .run_with(29_750, |u| assert!(!u.status().overrun_signal));
    run.u
        .run_with(30_000, |u| assert!(u.status().overrun_signal));
    run.signal(false);
    run.u
        .run_with(59_750, |u| assert!(u.status().overrun_signal));
    run.u.run(STEP_MS);
    assert!(!run.u.status().overrun_signal);
    // `stop`: never.
    let mut run = Run::blind(settings(Fallback::Stop, 60), 15);
    run.u
        .run_with(120_000, |u| assert!(!u.status().overrun_signal));
}
