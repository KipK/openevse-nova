//! Load shedding on the whole charger (change `m2-load-shedding`, tasks 3.10 and 3.11), against
//! the fake controller. The harness hands the settings and the readings over at every control
//! turn, as core 1 does, and refuses any `$FE` or `$SB` while the shedding cap is under 6000 mA.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, config, normal, ChargerHarness, Grid, EXTERNAL};
use evse_core::charger::{
    ChargeStatus, Command, Mode, PauseCause, PausedBy, Rejected, DEFAULT_RESUME_DWELL_MS,
    MIN_OFF_MS,
};
use evse_core::constraints::{CapSource, CapState, ControllerTarget, Gate, Gates};
use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::shedder::{Reason, SheddingState};
use evse_core::shedding::{Fallback, Settings};
use link_support::{Cause, FakeController, FrontButton, Override};
use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use std::cell::RefCell;
use Quantity::{
    GridCurrentL1, GridCurrentL2, GridCurrentL3, GridPower, GridPowerLimit, GridVoltage,
};

const DWELL_MS: u64 = DEFAULT_RESUME_DWELL_MS as u64;

fn power_limit(power_limit_w: u32, fallback: Fallback) -> Settings {
    Settings {
        enabled: true,
        power_limit_w,
        fallback,
        rise_filter_s: 0,
        ..Settings::DISABLED
    }
}

fn controller() -> FakeController {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl
}

fn milli(q: Quantity, value: i32) -> i32 {
    match q {
        GridCurrentL1 | GridCurrentL2 | GridCurrentL3 | GridVoltage => value,
        _ => value * 1000,
    }
}

/// A live reading (W, mA or mV) received now, read by the next control turn.
fn put(h: &mut ChargerHarness, q: Quantity, value: i32) {
    let reading = RawReading::live(Ok(milli(q, value)), h.now);
    h.grid.as_mut().unwrap().readings[q.index()] = Some(reading);
}

/// `value` received every 5 s for `ms`.
fn feed(h: &mut ChargerHarness, q: Quantity, value: i32, ms: u64) {
    let end = h.now + ms;
    while h.now < end {
        put(h, q, value);
        let left = end - h.now;
        h.advance(left.min(5_000));
    }
}

/// Charging at `limit_a` with shedding on (9,000 W, single phase, 230 V) and grid power live at
/// `power_w`, the vehicle's draw included, for 20 s.
fn charging(limit_a: u32, fallback: Fallback, power_w: i32) -> ChargerHarness {
    charging_on(controller(), limit_a, fallback, power_w)
}

fn charging_on(
    ctl: FakeController,
    limit_a: u32,
    fallback: Fallback,
    power_w: i32,
) -> ChargerHarness {
    let mut h = ChargerHarness::new(config(), normal(limit_a * 1000), ctl);
    h.grid = Some(Grid::new(power_limit(9_000, fallback)));
    h.start();
    feed(&mut h, GridPower, 0, 80_000);
    feed(&mut h, GridPower, power_w, 20_000);
    assert_eq!(h.status(), ChargeStatus::Charging);
    assert_eq!(h.ctl.capacity_a, limit_a as u8);
    h
}

fn below_minimum() -> Gates {
    let mut gates = Gates::NONE;
    gates.insert(Gate::BelowMinimum);
    gates
}

fn wakes(h: &ChargerHarness, from: usize) -> usize {
    h.count(from, "FE") + h.count(from, "SB")
}

/// The fallback `stop` in force: the meter died, the controller sleeps by Nova's pause.
fn stopped_by_shedding(limit_a: u32) -> ChargerHarness {
    let mut h = charging(limit_a, Fallback::Stop, 3_000);
    let refresh_ms = u64::from(Settings::DISABLED.refresh_delay_s) * 1000;
    h.advance(refresh_ms + 1_000);
    assert_eq!(h.shedding_cap_ma(), Some(0));
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.ch.state(h.now).closed, below_minimum());
    h
}

// ---- 3.10: the cap acts --------------------------------------------------------------------

#[test]
fn scenario_oven_switched_on() {
    let mut h = charging(32, Fallback::Stop, 8_000);
    let from = h.sent.len();
    let received = h.now;
    // 32 A draws 7,360 W; 2,760 W over the limit is 12 A.
    put(&mut h, GridPower, 11_760);
    h.advance(1_000);
    assert_eq!(h.control_frames_from(from), ["SC 20 V"]);
    let sc = h.index_of(from, "SC 20 V").unwrap();
    assert!(h.sent[sc].at_ms <= received + 1_000);
    let s = h.ch.state(h.now);
    assert_eq!(
        (s.permitted_ma, s.binding),
        (20_000, CapSource::LoadShedding)
    );
}

#[test]
fn scenario_less_room_without_an_overload() {
    let mut h = charging(32, Fallback::Stop, 3_000);
    // A vehicle that takes 10 A of the 32.
    h.ctl.gg_ma = Some(10_000);
    feed(&mut h, GridPower, 3_000, 20_000);
    assert_eq!(h.ch.state(h.now).permitted_ma, 32_000);
    // 2,300 W left.
    feed(&mut h, GridPower, 6_700, 6_000);
    assert_eq!(h.ch.state(h.now).permitted_ma, 32_000);
    feed(&mut h, GridPower, 6_700, 3_000);
    assert_eq!(h.ch.state(h.now).permitted_ma, 20_000);
}

#[test]
fn scenario_power_limit_lowered_during_a_charge() {
    let mut h = charging(16, Fallback::Stop, 8_000);
    // 6 A less than what the grid gives now.
    h.grid.as_mut().unwrap().settings.power_limit_w = 6_620;
    h.advance(1_000);
    assert_eq!(h.ch.state(h.now).permitted_ma, 10_000);
    assert_eq!(h.ctl.capacity_a, 10);
}

#[test]
fn scenario_shedding_enabled() {
    // Enabled with live inputs: at no turn does the current move.
    let mut h = ChargerHarness::new(config(), normal(16_000), controller());
    h.grid = Some(Grid::new(Settings::DISABLED));
    h.start();
    feed(&mut h, GridPower, 5_320, 60_000);
    assert_eq!(h.ch.state(h.now).shedding.state, SheddingState::Off);
    let from = h.sent.len();
    h.grid.as_mut().unwrap().settings = power_limit(9_000, Fallback::Stop);
    for _ in 0..60 {
        put(&mut h, GridPower, 5_320);
        h.advance(500);
        assert_eq!(h.ch.state(h.now).permitted_ma, 16_000);
    }
    assert_eq!(h.shedding_cap_ma(), Some(32_000));
    assert_eq!(h.control_frames_from(from), [""; 0]);
}

#[test]
fn three_phases_need_three_currents() {
    let mut h = charging(16, Fallback::Min, 3_000);
    h.grid.as_mut().unwrap().settings = Settings {
        current_limit_ma: 32_000,
        ..power_limit(0, Fallback::Min)
    };
    h.advance(500);
    let needed = |h: &ChargerHarness| h.ch.shedding_inputs().map(|i| i.is_some());
    assert_eq!(needed(&h), [false, true, false, false]);
    h.set_installer(32_000, 3);
    assert_eq!(needed(&h), [false, true, true, true]);
}

#[test]
fn a_change_of_the_phase_count_scales_the_power_cap() {
    let mut h = charging(16, Fallback::Min, 8_000);
    assert_eq!(h.shedding_cap_ma(), Some(20_347));
    h.set_installer(32_000, 3);
    feed(&mut h, GridPower, 8_000, 20_000);
    assert_eq!(h.shedding_cap_ma(), Some(17_449));
}

#[test]
fn the_state_tells_the_fallback_and_its_reason() {
    let h = stopped_by_shedding(16);
    let s = h.ch.state(h.now);
    assert_eq!(
        s.shedding.state,
        SheddingState::Fallback {
            kind: Fallback::Stop,
            reason: Reason::InputStale,
        }
    );
    assert_eq!(s.shedding.power_limit_w, Some(9_000));
    assert_eq!((s.permitted_ma, s.binding), (0, CapSource::LoadShedding));
    assert_eq!(s.status, by_nova(PauseCause::Gate));
}

/// `resolve_now` reads the cap that the last evaluation stored: the state and the target agree.
#[test]
fn a_reading_acts_in_the_input_call_that_follows_it() {
    let mut h = charging(32, Fallback::Stop, 8_000);
    put(&mut h, GridPower, 11_760);
    h.hand_over_grid();
    assert_eq!(h.ch.state(h.now).permitted_ma, 32_000);
    h.ch.handle_tick(h.now);
    assert_eq!(h.ch.state(h.now).permitted_ma, 20_000);
}

// ---- 3.10: with the resume rules and the other pauses (D7) ----------------------------------

#[test]
fn scenario_boot_waits_for_live_inputs() {
    let mut h = ChargerHarness::new(config(), normal(16_000), controller());
    h.grid = Some(Grid::new(power_limit(9_000, Fallback::Stop)));
    h.start();
    h.advance(120_000);
    assert_eq!(h.ctl.state, 0xFE);
    let from = h.sent.len();
    feed(&mut h, GridPower, 3_000, 5_000);
    assert_eq!(h.shedding_cap_ma(), Some(0));
    let live = h.now;
    feed(&mut h, GridPower, 3_000, 60_000);
    assert_eq!(h.count(from, "FE"), 1);
    let fe = h.index_of(from, "FE").unwrap();
    assert!(h.sent[fe].at_ms >= live + DWELL_MS);
}

#[test]
fn scenario_meter_back_after_a_stop() {
    let mut h = stopped_by_shedding(32);
    h.grid.as_mut().unwrap().settings.rise_filter_s = 300;
    h.advance(60_000);
    let from = h.sent.len();
    // No vehicle current in it: 16 A of room.
    feed(&mut h, GridPower, 5_320, 5_000);
    put(&mut h, GridPower, 5_320);
    let live = h.now;
    h.advance(1);
    let s = h.ch.state(h.now);
    assert_eq!(h.shedding_cap_ma(), Some(16_000));
    assert!(s.closed.is_empty());
    feed(&mut h, GridPower, 5_320, DWELL_MS - 10);
    assert_eq!(wakes(&h, from), 0);
    feed(&mut h, GridPower, 5_320, 5_000);
    assert_eq!(h.count(from, "FE"), 1);
    assert!(h.now < live + DWELL_MS + 6_000);
    assert_eq!(h.ctl.capacity_a, 16);
}

/// Two limits set, the topic of one removed during the charge, then put back (F1).
#[test]
fn scenario_topic_of_a_set_limit_removed_during_a_charge() {
    // The MQTT settings stored: a new revision, no reading kept.
    let store_topics = |h: &mut ChargerHarness, configured: u16| {
        let grid = h.grid.as_mut().unwrap();
        grid.rev += 1;
        grid.configured = configured;
        grid.readings = [None; Quantity::COUNT];
        h.advance(500);
    };
    let feed_both = |h: &mut ChargerHarness, ms: u64| {
        let end = h.now + ms;
        while h.now < end {
            // No topic, no reading.
            for q in [GridPower, GridCurrentL1] {
                if h.grid.as_ref().unwrap().configured & (1 << q.index()) != 0 {
                    put(h, q, if q == GridPower { 5_320 } else { 23_000 });
                }
            }
            let left = end - h.now;
            h.advance(left.min(5_000));
        }
    };
    for removed in [GridPower, GridCurrentL1] {
        let mut h = charging(16, Fallback::Stop, 5_320);
        feed_both(&mut h, 20_000);
        h.grid.as_mut().unwrap().settings.current_limit_ma = 60_000;
        feed_both(&mut h, 20_000);
        assert_eq!(h.status(), ChargeStatus::Charging);

        store_topics(&mut h, 0b11_1111 & !(1 << removed.index()));
        // The other input is live again, and that is not enough.
        feed_both(&mut h, 120_000);
        let reason = |h: &ChargerHarness| match h.ch.state(h.now).shedding.state {
            SheddingState::Fallback { reason, .. } => Some(reason),
            _ => None,
        };
        assert_eq!(reason(&h), Some(Reason::InputMissing), "{removed:?}");
        assert_eq!(h.shedding_cap_ma(), Some(0));
        assert_eq!(h.ctl.state, 0xFE);

        store_topics(&mut h, 0b11_1111);
        let from = h.sent.len();
        assert_eq!(reason(&h), Some(Reason::WaitingReadings));
        feed_both(&mut h, 5_000);
        assert_eq!(h.shedding_cap_ma(), Some(0), "one reading is not enough");
        let live = h.now;
        feed_both(&mut h, DWELL_MS - 10);
        assert_eq!(reason(&h), None);
        assert_eq!(wakes(&h, from), 0);
        feed_both(&mut h, 5_000);
        assert_eq!(h.count(from, "FE"), 1);
        let fe = h.index_of(from, "FE").unwrap();
        assert!(h.sent[fe].at_ms >= live + DWELL_MS);
        assert_eq!(h.ctl.capacity_a, 16);
    }
}

/// The dwell is still a pause: nothing is drawn, so every fall is at once.
#[test]
fn a_reading_within_its_limits_lowers_at_once_during_the_dwell() {
    let mut h = stopped_by_shedding(16);
    feed(&mut h, GridPower, 5_320, 6_000);
    assert_eq!(h.shedding_cap_ma(), Some(16_000));
    assert!(matches!(
        h.ch.state(h.now).requested,
        ControllerTarget::Run { .. }
    ));
    assert_eq!(h.ctl.state, 0xFE);
    put(&mut h, GridPower, 7_000);
    h.advance(500);
    assert_eq!(h.shedding_cap_ma(), Some(8_695));
}

/// A boot-locked controller in 0x00 draws nothing either.
#[test]
fn a_reading_within_its_limits_lowers_at_once_on_a_controller_held_at_boot() {
    let mut h = charging(16, Fallback::Min, 3_680);
    let bytes = h.ctl.boot(h.now, false);
    h.inject(&bytes);
    // The current of before the reboot leaves the 7 s window.
    h.advance(12_000);
    assert_eq!(h.ctl.state, 0x00);
    let before = h.shedding_cap_ma().unwrap();
    put(&mut h, GridPower, 7_000);
    h.advance(500);
    assert!(before > 8_695);
    assert_eq!(h.shedding_cap_ma(), Some(8_695));
}

/// A user pause counts from its command, not from the controller's sleep.
#[test]
fn a_reading_within_its_limits_lowers_at_once_from_the_users_pause() {
    let mut h = charging(16, Fallback::Min, 3_680);
    h.advance(1);
    let before = h.shedding_cap_ma().unwrap();
    h.ctl.override_next("FS", Override::Mute);
    h.command(Command::Pause).unwrap();
    assert_eq!(h.ctl.state, 0x03, "the $FS is lost");
    // 16 A drawn and 1,000 W left: 20,347 mA.
    put(&mut h, GridPower, 8_000);
    h.advance(100);
    assert_eq!(h.ctl.state, 0x03);
    assert!(before > 20_347);
    assert_eq!(h.shedding_cap_ma(), Some(20_347));
}

/// The charger with its vehicle in state B: plugged in, drawing nothing.
fn vehicle_waits(h: &mut ChargerHarness) {
    h.ctl.state = 0x02;
    h.ctl.awake_state = 0x02;
    let line = h.ctl.at_line();
    h.inject(&line);
}

/// Safety review 3.13, H1 (a): the vehicle does not start again after a pause. The readings show
/// the house alone, 16 A of room: the vehicle's last current must not be added to it.
#[test]
fn a_vehicle_that_waits_in_b_after_a_pause_gives_no_room() {
    for rise_filter_s in [0, 60] {
        let mut h = charging(32, Fallback::Stop, 5_320);
        h.grid.as_mut().unwrap().settings.rise_filter_s = rise_filter_s;
        put(&mut h, GridPower, 9_000);
        h.ctl.gg_ma = Some(16_000);
        feed(&mut h, GridPower, 9_000, 20_000);
        h.command(Command::Pause).unwrap();
        feed(&mut h, GridPower, 5_320, 40_000);
        h.command(Command::Resume).unwrap();
        h.ctl.awake_state = 0x02;
        for _ in 0..40 {
            feed(&mut h, GridPower, 5_320, 5_000);
            assert!(
                h.shedding_cap_ma().unwrap() <= 16_000,
                "{:?}",
                h.shedding_cap_ma()
            );
        }
        assert_eq!(h.ctl.state, 0x02);
    }
}

/// H1 (b): the vehicle stops by itself at 26 A, then the house rises to 8,000 W.
#[test]
fn a_vehicle_that_stops_by_itself_gives_no_room() {
    let mut h = charging(32, Fallback::Min, 3_000);
    h.ctl.gg_ma = Some(26_000);
    feed(&mut h, GridPower, 8_980, 20_000);
    vehicle_waits(&mut h);
    feed(&mut h, GridPower, 3_000, 15_000);
    feed(&mut h, GridPower, 8_000, 15_000);
    assert_eq!(h.shedding_cap_ma(), Some(4_347));
}

/// The current and the power shown go to 0 with the relay.
#[test]
fn the_state_shows_no_current_after_a_pause_and_after_an_unplug() {
    let shown = |h: &ChargerHarness| {
        let s = h.ch.state(h.now);
        (
            s.measured_current_ma.unwrap().value,
            s.power_w.unwrap().value,
        )
    };
    let mut h = charging(16, Fallback::Stop, 3_680);
    assert_eq!(shown(&h), (16_000, 3_680));
    h.command(Command::Pause).unwrap();
    // 3 s for the relay, 1 s for the poll.
    h.advance(4_500);
    assert_eq!(shown(&h), (0, 0));

    let mut h = charging(16, Fallback::Stop, 3_680);
    h.ctl.state = 0x01;
    h.ctl.awake_state = 0x01;
    let line = h.ctl.at_line();
    h.inject(&line);
    h.advance(1_500);
    assert_eq!(shown(&h), (0, 0));
}

#[test]
fn scenario_user_pause_during_a_shedding_pause() {
    let mut h = charging(16, Fallback::Stop, 3_000);
    h.command(Command::Pause).unwrap();
    let refresh_ms = u64::from(Settings::DISABLED.refresh_delay_s) * 1000;
    h.advance(refresh_ms + 5_000);
    assert_eq!(h.shedding_cap_ma(), Some(0));
    // Refused as behind any closed gate, and the user pause stays.
    assert_eq!(
        h.command(Command::Resume),
        Err(Rejected::GateClosed(below_minimum()))
    );
    let from = h.sent.len();
    feed(&mut h, GridPower, 3_000, 180_000);
    assert!(h.ch.state(h.now).closed.is_empty());
    assert_eq!(wakes(&h, from), 0);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    h.command(Command::Resume).unwrap();
    h.advance(1_000);
    assert_eq!(h.count(from, "FE"), 1);
}

#[test]
fn scenario_off_then_normal_during_a_shedding_pause() {
    let mut h = stopped_by_shedding(16);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(5_000);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(120_000);
    assert_eq!(wakes(&h, from), 0);
    feed(&mut h, GridPower, 3_000, 5_000);
    let live = h.now;
    feed(&mut h, GridPower, 3_000, 120_000);
    assert_eq!(h.count(from, "FE"), 1);
    assert!(h.sent[h.index_of(from, "FE").unwrap()].at_ms >= live + DWELL_MS);
}

#[test]
fn a_resume_refused_during_the_stop_does_not_come_later() {
    // An external stop, which only an accepted resume ends, then the shedding stop.
    let mut h = charging(16, Fallback::Stop, 3_000);
    let bytes = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&bytes);
    h.advance(200_000);
    assert_eq!(h.shedding_cap_ma(), Some(0));
    let refused = h.command(Command::Resume);
    assert_eq!(refused, Err(Rejected::GateClosed(below_minimum())));
    let from = h.sent.len();
    feed(&mut h, GridPower, 3_000, 180_000);
    assert!(h.ch.state(h.now).closed.is_empty());
    assert_eq!((wakes(&h, from), h.status()), (0, EXTERNAL));
    h.command(Command::Resume).unwrap();
    h.advance(1_000);
    assert_eq!(h.count(from, "FE"), 1);
}

#[test]
fn an_external_stop_stays_after_the_shedding_stop() {
    let mut h = charging(16, Fallback::Stop, 3_000);
    let bytes = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&bytes);
    assert_eq!(h.status(), EXTERNAL);
    h.advance(200_000);
    assert_eq!(h.shedding_cap_ma(), Some(0));
    let from = h.sent.len();
    feed(&mut h, GridPower, 3_000, 180_000);
    assert!(h.ch.state(h.now).closed.is_empty());
    assert_eq!(wakes(&h, from), 0);
    assert_eq!(h.status(), EXTERNAL);
}

#[test]
fn scenario_update_during_a_shedding_pause() {
    let mut h = stopped_by_shedding(16);
    assert!(h.ch.state(h.now).pause_confirmed_at_ms.is_some());
    // The new image starts with the hand-over note; its inputs start from nothing.
    let settings = h.ch.settings();
    h.restart_nova_handover(settings, h.now);
    let from = h.sent.len();
    assert_eq!(h.shedding_cap_ma(), Some(0));
    assert!(matches!(
        h.status(),
        ChargeStatus::Paused {
            by: PausedBy::Nova(_)
        }
    ));
    feed(&mut h, GridPower, 3_000, 5_000);
    let live = h.now;
    feed(&mut h, GridPower, 3_000, 120_000);
    assert_eq!(h.count(from, "FE"), 1);
    assert!(h.sent[h.index_of(from, "FE").unwrap()].at_ms >= live + DWELL_MS);
}

#[test]
fn a_link_cut_during_a_stop_ends_nothing() {
    let mut h = stopped_by_shedding(16);
    let from = h.sent.len();
    h.ctl.mute = true;
    h.advance(60_000);
    assert_eq!(h.shedding_cap_ma(), Some(0));
    h.ctl.mute = false;
    h.advance(120_000);
    assert_eq!(wakes(&h, from), 0);
    assert_eq!(h.ctl.state, 0xFE);
}

/// The pause cannot be sent while the link is down; it is sent once it is back.
#[test]
fn a_stop_that_starts_during_a_link_cut_acts_after_it() {
    let mut h = charging(16, Fallback::Stop, 3_000);
    h.ctl.mute = true;
    h.advance(200_000);
    assert_eq!(h.shedding_cap_ma(), Some(0));
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.ctl.capacity_a, 6, "the controller's own fallback");
    h.ctl.mute = false;
    h.advance(30_000);
    assert_eq!(h.ctl.state, 0xFE);
}

#[derive(Clone, Debug)]
enum Op {
    Advance(u64),
    Cmd(Command),
    Press(bool),
    LocalWake,
    LocalSleep,
    Reboot {
        asleep: bool,
        notice: bool,
        /// The next `$SC`, sent again at once, gets no answer.
        lost: bool,
    },
    Cut(u64),
    /// A cut with a controller reboot in the middle.
    CutWithReboot(u64),
    UpdateHold(bool),
    /// A reading that is no way out of the stop: retained, or in error.
    Retained(i32),
    Error,
    /// Live readings of this power, W, every 5 s for this long, s; 0: one, for the next turn.
    Live(i32, u64),
}

fn op() -> impl Strategy<Value = Op> {
    let command = prop_oneof![
        1 => any::<bool>().prop_map(|off| Command::SetMode(if off { Mode::Off } else { Mode::Normal })),
        1 => (6_000u32..=32_000).prop_map(|limit_ma| Command::SetPermanentLimit { limit_ma }),
        1 => Just(Command::Pause),
        3 => Just(Command::Resume),
    ];
    prop_oneof![
        5 => (1u64..40_000).prop_map(Op::Advance),
        5 => command.prop_map(Op::Cmd),
        3 => any::<bool>().prop_map(Op::Press),
        1 => Just(Op::LocalWake),
        1 => Just(Op::LocalSleep),
        2 => any::<(bool, bool, bool)>().prop_map(|(asleep, notice, lost)| Op::Reboot { asleep, notice, lost }),
        1 => (1u64..60_000).prop_map(Op::Cut),
        1 => any::<bool>().prop_map(Op::UpdateHold),
        1 => (0i32..9_000).prop_map(Op::Retained),
        1 => Just(Op::Error),
    ]
}

fn apply(h: &mut ChargerHarness, op: Op) {
    let running = !h.ctl.boot_locked;
    let state = h.ctl.state;
    match op {
        Op::Advance(ms) => h.advance(ms),
        Op::Cmd(cmd) => {
            let _ = h.command(cmd);
        }
        Op::Press(long) => {
            h.read_the_boot();
            let state = h.ctl.state;
            let bytes = h.ctl.press_button(h.now, long);
            h.inject(&bytes);
            // A press with nothing on the wire is seen by the next `$GS` only.
            if bytes.is_empty() && h.ctl.state != state {
                h.advance(6_000);
            }
        }
        Op::LocalWake if running && state == 0xFE => {
            let bytes = h.ctl.wake_by_itself(h.now);
            h.inject(&bytes);
        }
        Op::LocalSleep if running && matches!(state, 0x01..=0x03) => {
            let bytes = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
            h.inject(&bytes);
        }
        Op::Reboot {
            asleep,
            notice,
            lost,
        } => {
            if lost {
                h.ctl.override_next("SC", Override::Mute);
            }
            let bytes = h.ctl.boot(h.now, asleep && notice);
            if notice {
                h.inject(&bytes);
            } else {
                h.unread_boot_until_ms = h.now + 6_000;
            }
        }
        Op::Cut(ms) => {
            h.ctl.mute = true;
            h.advance(ms);
            h.ctl.mute = false;
        }
        Op::CutWithReboot(ms) => {
            h.ctl.mute = true;
            h.advance(ms / 2);
            h.ctl.boot(h.now, false);
            h.advance(ms / 2);
            h.ctl.mute = false;
        }
        Op::UpdateHold(on) => {
            h.hold_for_update(u32::from(on));
        }
        Op::Retained(w) => {
            let reading = RawReading::retained(Ok(w * 1000), h.now);
            h.grid.as_mut().unwrap().readings[GridPower.index()] = Some(reading);
        }
        Op::Error => {
            let reading = RawReading::live(Err(PayloadError::NotANumber), h.now);
            h.grid.as_mut().unwrap().readings[GridPower.index()] = Some(reading);
        }
        Op::Live(w, s) => {
            put(h, GridPower, w);
            feed(h, GridPower, w, s * 1000);
        }
        Op::LocalWake | Op::LocalSleep => {}
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// INV18, "Commands during a shedding pause". No live reading ever comes, so whatever the
    /// charger computes, the fallback `stop` holds from the first turn: nothing may wake the
    /// controller. The harness checks the same for every frame of every test here.
    #[test]
    fn scenario_commands_during_a_shedding_pause(
        ops in proptest::collection::vec(op(), 1..40),
    ) {
        let mut h = ChargerHarness::new(config(), normal(16_000), controller());
        h.grid = Some(Grid::new(power_limit(9_000, Fallback::Stop)));
        h.start();
        for op in ops {
            apply(&mut h, op);
            prop_assert_eq!(h.shedding_cap_ma(), Some(0));
        }
        prop_assert_eq!(wakes(&h, 0), 0);
        h.advance(30_000);
        prop_assert!(!matches!(h.ctl.state, 0x02 | 0x03), "{:#04x}", h.ctl.state);
    }
}

/// Cases of [`scenario_commands_while_live_readings_pause_and_resume`] that took each path.
#[derive(Default)]
struct Counts {
    cases: u32,
    /// Paused by a reading, all inputs live or under the fallback `min`.
    pause_by_a_reading: u32,
    wake_after_a_pause: u32,
    reboot_during_a_pause: u32,
    cut_during_a_pause: u32,
}

/// INV18 with live readings that pause and resume the charge, under both fallbacks. The harness
/// checks each `$FE`, `$SB` and `$SC` against the cap of the turn that sends it.
#[test]
fn scenario_commands_while_live_readings_pause_and_resume() {
    let step = prop_oneof![
        12 => op(),
        1 => (1u64..60_000).prop_map(Op::CutWithReboot),
        6 => (-2_000i32..14_000, prop_oneof![1 => Just(0), 2 => 1u64..60])
            .prop_map(|(w, s)| Op::Live(w, s)),
    ];
    let strategy = (
        proptest::collection::vec(step, 1..40),
        prop_oneof![Just(Fallback::Stop), Just(Fallback::Min)],
        prop_oneof![Just(0u16), Just(20)],
    );
    let counts = RefCell::new(Counts::default());
    let mut runner = TestRunner::new(ProptestConfig {
        source_file: Some(file!()),
        ..ProptestConfig::with_cases(10_000)
    });
    let result = runner.run(&strategy, |(ops, fallback, rise_filter_s)| {
        let mut h = ChargerHarness::new(config(), normal(32_000), controller());
        h.grid = Some(Grid::new(Settings {
            rise_filter_s,
            ..power_limit(9_000, fallback)
        }));
        // As on the wire: two readings of the controller state never share a millisecond.
        h.gs_latency_ms = 5;
        h.start();
        let mut paused_from = None;
        let (mut by_a_reading, mut reboot, mut cut) = (false, false, false);
        for op in ops {
            if h.shedding_cap_ma().is_some_and(|ma| ma < 6_000) {
                paused_from.get_or_insert(h.sent.len());
                by_a_reading |= fallback == Fallback::Min
                    || h.ch.state(h.now).shedding.state == SheddingState::Active;
                reboot |= matches!(op, Op::Reboot { .. } | Op::CutWithReboot(_));
                cut |= matches!(op, Op::Cut(_) | Op::CutWithReboot(_));
            }
            apply(&mut h, op);
        }
        h.advance(30_000);
        let cap_ma = h.shedding_cap_ma().unwrap_or(u32::MAX);
        if matches!(h.ctl.state, 0x02 | 0x03) {
            let applied_ma = u32::from(h.ctl.capacity_a) * 1000;
            prop_assert!(applied_ma <= cap_ma, "{applied_ma} mA, cap {cap_ma} mA");
        }
        let mut c = counts.borrow_mut();
        c.cases += 1;
        c.pause_by_a_reading += u32::from(by_a_reading);
        c.wake_after_a_pause += u32::from(paused_from.is_some_and(|from| wakes(&h, from) > 0));
        c.reboot_during_a_pause += u32::from(reboot);
        c.cut_during_a_pause += u32::from(cut);
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    let c = counts.into_inner();
    for (what, n, min) in [
        ("pause by a reading", c.pause_by_a_reading, 40),
        ("wake after a pause", c.wake_after_a_pause, 25),
        ("reboot during a pause", c.reboot_during_a_pause, 20),
        ("link cut during a pause", c.cut_during_a_pause, 15),
    ] {
        let share = n * 100 / c.cases;
        eprintln!("{what}: {share} %");
        assert!(share >= min, "{what}: {share} % < {min} %");
    }
}

/// A reading over the limit comes in the turn that learns of a controller reboot: the first `$SC`
/// is within the new cap (scenario "Load shedding cap falls in the turn of a controller reboot").
#[test]
fn a_reboot_seen_with_an_overload_is_corrected_in_the_same_resync() {
    let mut h = charging(32, Fallback::Min, 8_000);
    let from = h.sent.len();
    put(&mut h, GridPower, 11_760);
    let bytes = h.ctl.boot(h.now, false);
    let now = h.now;
    h.inject(&bytes);
    assert_eq!(h.now, now);
    let frames = h.control_frames_from(from);
    assert_eq!(frames[0], "SC 20 V");
    assert_eq!(h.ctl.capacity_a, 20);
}

/// The same turn, and the re-sent `$SC 20 V` gets no answer: the controller stays at 32 A until the
/// retry, at the reply timeout.
#[test]
fn a_lost_resend_within_a_lower_cap_is_retried_at_the_reply_timeout() {
    let mut h = charging(32, Fallback::Min, 8_000);
    let from = h.sent.len();
    put(&mut h, GridPower, 11_760);
    let bytes = h.ctl.boot(h.now, false);
    h.ctl.override_next("SC", Override::Mute);
    h.inject(&bytes);
    h.advance(1_999);
    assert_eq!(h.control_frames_from(from), ["SC 20 V"]);
    assert_eq!(h.ctl.capacity_a, 32);
    h.advance(1);
    assert_eq!(
        h.control_frames_from(from)[..3],
        ["SC 20 V", "SC 6 V", "SC 20 V"]
    );
    assert_eq!(h.ctl.capacity_a, 20);
}

/// The cap falls to 0 in the turn that learns of a reboot, and no frame is lost. The controller
/// waits in 0x00 with its boot lock, is awake without it, or sleeps by its delay timer.
#[test]
fn a_pause_in_the_turn_of_a_reboot_starts_with_the_minimum_current() {
    for (boot_lock, asleep, state) in [
        (true, false, 0x00),
        (false, false, 0x03),
        (false, true, 0xFE),
    ] {
        let mut h = charging(32, Fallback::Stop, 8_000);
        h.ctl.boot_lock_enabled = boot_lock;
        let from = h.sent.len();
        put(&mut h, GridPower, 20_000);
        let bytes = h.ctl.boot(h.now, asleep);
        assert_eq!((h.ctl.state, h.ctl.capacity_a), (state, 32));
        h.inject(&bytes);
        assert_eq!(h.shedding_cap_ma(), Some(0));
        assert_eq!(
            h.control_frames_from(from),
            ["SC 6 V", "FS"],
            "{state:#04x}"
        );
        assert_eq!((h.ctl.state, h.ctl.capacity_a), (0xFE, 6));
    }
}

// ---- 3.11: properties on the output ---------------------------------------------------------

/// One step of a grid history: what each quantity receives, then a time.
#[derive(Clone, Debug)]
struct GridStep {
    quantity: Quantity,
    kind: Kind,
    /// Thousandths of its range, 0 to 1000.
    value: i32,
    after_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Live,
    Retained,
    Error,
    Cleared,
}

fn grid_step() -> impl Strategy<Value = GridStep> {
    let quantity = prop_oneof![
        4 => Just(GridPower),
        3 => Just(GridCurrentL1),
        1 => Just(GridVoltage),
        1 => Just(GridPowerLimit),
    ];
    let kind = prop_oneof![
        8 => Just(Kind::Live),
        4 => Just(Kind::Retained),
        1 => Just(Kind::Error),
        1 => Just(Kind::Cleared),
    ];
    (
        quantity,
        kind,
        0i32..=1_000,
        prop_oneof![1u64..2_000, 2_000u64..12_000],
    )
        .prop_map(|(quantity, kind, value, after_ms)| GridStep {
            quantity,
            kind,
            value,
            after_ms,
        })
}

fn reading(s: &GridStep, now: u64) -> Option<RawReading> {
    let value = match s.quantity {
        // −3 to 13 kW around the 9 kW limit, 0 to 60 A around 40 A.
        GridPower => (s.value * 16 - 3_000) * 1000,
        GridVoltage => 80_000 + s.value * 400,
        GridPowerLimit => (3_000 + s.value * 9) * 1000,
        _ => s.value * 60,
    };
    match s.kind {
        Kind::Live => Some(RawReading::live(Ok(value), now)),
        Kind::Retained => Some(RawReading::retained(Ok(value), now)),
        Kind::Error => Some(RawReading::live(Err(PayloadError::NotANumber), now)),
        Kind::Cleared => None,
    }
}

/// The permitted current after every turn, 500 ms apart at most.
fn permitted(steps: &[GridStep], settings: Settings, retained: bool) -> Vec<u32> {
    let mut h = ChargerHarness::new(config(), normal(32_000), controller());
    h.grid = Some(Grid::new(settings));
    h.start();
    let mut out = Vec::new();
    for s in steps {
        // The dynamic limit is accepted retained, by design: it is not one of these readings.
        let keep = retained || s.kind != Kind::Retained || s.quantity == GridPowerLimit;
        let slot = &mut h.grid.as_mut().unwrap().readings[s.quantity.index()];
        *slot = if keep { reading(s, h.now) } else { None };
        let end = h.now + s.after_ms;
        while h.now < end {
            let left = end - h.now;
            h.advance(left.min(500));
            out.push(h.ch.state(h.now).permitted_ma);
        }
    }
    out
}

fn settings() -> impl Strategy<Value = Settings> {
    (
        prop_oneof![Just(0u32), Just(9_000)],
        prop_oneof![Just(0u32), Just(40_000)],
        prop_oneof![Just(5u16), Just(20), Just(60)],
        prop_oneof![Just(Fallback::Stop), Just(Fallback::Min)],
        prop_oneof![Just(0u16), Just(20), Just(60), Just(300)],
    )
        .prop_map(
            |(power_limit_w, current_limit_ma, refresh_delay_s, fallback, rise_filter_s)| {
                Settings {
                    enabled: true,
                    power_limit_w,
                    current_limit_ma,
                    refresh_delay_s,
                    fallback,
                    rise_filter_s,
                }
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// INV2 is about the same controller and commanded currents: `shedding_cap_properties.rs` has
    /// that scenario. Here the vehicle follows, so the two runs part once only the one with the
    /// retained readings pauses (`after_a_pause_of_its_own_…`); until then it is never higher.
    #[test]
    fn property_retained_readings_only_lower_until_they_pause(
        steps in proptest::collection::vec(grid_step(), 1..40),
        settings in settings(),
    ) {
        let with = permitted(&steps, settings, true);
        let without = permitted(&steps, settings, false);
        for (turn, (with, without)) in with.iter().zip(&without).enumerate() {
            prop_assert!(with <= without, "turn {turn}: {with} with, {without} without");
            if *with < 6_000 && *without >= 6_000 {
                break;
            }
        }
    }

    /// INV2 for the voltage: a retained one changes nothing at all.
    #[test]
    fn property_a_retained_voltage_changes_nothing(
        mut steps in proptest::collection::vec(grid_step(), 1..40),
        settings in settings(),
    ) {
        for s in &mut steps {
            if s.quantity != GridVoltage && s.kind == Kind::Retained {
                s.kind = Kind::Live;
            }
        }
        prop_assert_eq!(permitted(&steps, settings, true), permitted(&steps, settings, false));
    }

    /// INV6: shedding never raises the current.
    #[test]
    fn property_shedding_only_lowers(
        steps in proptest::collection::vec(grid_step(), 1..40),
        settings in settings(),
    ) {
        let on = permitted(&steps, settings, true);
        let off = permitted(&steps, Settings { enabled: false, ..settings }, true);
        for (on, off) in on.iter().zip(&off) {
            prop_assert!(on <= off);
        }
    }
}

/// A pause that a retained reading causes can change what follows (INV2). A retained reading lowers the command, the vehicle
/// follows, and the next live reading, the same in both runs, is a house without room in one of
/// them only: that run pauses, and a shedding stop ends without the rise filter (D6, owner Q9).
/// Its cap is right for what its vehicle draws, but higher than the other run's.
#[test]
fn after_a_pause_of_its_own_the_run_with_retained_readings_can_be_higher() {
    let run = |retained: bool| {
        let mut h = charging(32, Fallback::Stop, 7_360);
        h.grid.as_mut().unwrap().settings.rise_filter_s = 300;
        if retained {
            // 12 A too much for a vehicle at 32 A.
            let reading = RawReading::retained(Ok(12_680_000), h.now);
            h.grid.as_mut().unwrap().readings[GridPower.index()] = Some(reading);
        }
        h.advance(20_000);
        // Over by 2,760 W: 20 A for the vehicle at 32 A, nothing for the one under it.
        put(&mut h, GridPower, 11_760);
        h.advance(500);
        let first = h.ch.state(h.now).permitted_ma;
        put(&mut h, GridPower, 3_000);
        h.advance(500);
        (first, h.ch.state(h.now).permitted_ma)
    };
    assert_eq!(run(false), (20_000, 20_000));
    assert_eq!(run(true), (0, 26_086));
}

/// The caps listed agree with the target after every reading.
#[test]
fn a_shedding_pause_is_the_gate_below_minimum_and_nothing_else() {
    let mut h = charging(16, Fallback::Stop, 3_000);
    put(&mut h, GridPower, 11_990);
    h.advance(500);
    let s = h.ch.state(h.now);
    assert_eq!(s.requested, ControllerTarget::Pause);
    assert_eq!(s.closed, below_minimum());
    let cap = s.caps.iter().find(|c| c.source == CapSource::LoadShedding);
    assert!(matches!(
        cap.map(|c| c.state),
        Some(CapState::Fresh {
            value_ma: 0..=5_999
        })
    ));
}

// ---- change `m2-pause-across-restart`, task 1.1: a Nova restart during a stop -----------------

/// Nova crashes and restarts now, with no reading kept: the readings live in RAM.
fn crash(h: &mut ChargerHarness) -> bool {
    h.grid.as_mut().unwrap().readings = [None; Quantity::COUNT];
    h.crash_nova()
}

/// 9,000 W of house load alone: no room for the vehicle.
fn stopped_by_the_house(fallback: Fallback) -> ChargerHarness {
    stop_by_the_house(controller(), fallback)
}

fn stop_by_the_house(ctl: FakeController, fallback: Fallback) -> ChargerHarness {
    let mut h = charging_on(ctl, 16, fallback, 8_000);
    feed(&mut h, GridPower, 12_000, 10_000);
    feed(&mut h, GridPower, 9_000, 60_000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    h
}

#[test]
fn scenario_restart_during_a_load_shedding_stop() {
    restart_during_a_load_shedding_stop(stopped_by_the_house(Fallback::Stop));
}

/// Change `m3-restart-without-button`.
#[test]
fn scenario_restart_on_a_controller_without_a_button() {
    let mut ctl = controller();
    ctl.button = FrontButton::Absent;
    restart_during_a_load_shedding_stop(stop_by_the_house(ctl, Fallback::Stop));
}

fn restart_during_a_load_shedding_stop(mut h: ChargerHarness) {
    assert!(crash(&mut h));
    let (start, from) = (h.nova_start_ms, h.sent.len());
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    // 5,000 W left at 230 V.
    let mut opened = None;
    while h.ctl.state == 0xFE {
        assert_eq!(h.status(), by_nova(PauseCause::Gate), "at {}", h.now);
        feed(&mut h, GridPower, 4_000, 1_000);
        if opened.is_none() && h.ch.state(h.now).closed.is_empty() {
            opened = Some(h.now);
        }
        assert!(h.now < start + 120_000, "no resume");
    }
    assert_eq!(h.count(from, "FE"), 1);
    let fe = h.sent[h.index_of(from, "FE").unwrap()].at_ms;
    // `opened` is read once a second.
    assert!(fe + 1_000 >= opened.unwrap() + DWELL_MS);
    feed(&mut h, GridPower, 4_000, 60_000);
    assert_eq!(h.status(), ChargeStatus::Charging);
    assert_eq!(h.count(from, "FE"), 1);
}

#[test]
fn scenario_user_pause_during_a_gate_pause() {
    let mut h = stopped_by_the_house(Fallback::Stop);
    assert!(h.ch.own_pause_to_hand_over());
    h.ch.command(h.now, Command::Pause).unwrap();
    assert!(!h.ch.own_pause_to_hand_over());
}

#[test]
fn scenario_user_pause_before_a_restart() {
    let mut h = stopped_by_the_house(Fallback::Stop);
    h.command(Command::Pause).unwrap();
    assert!(!crash(&mut h));
    let from = h.sent.len();
    feed(&mut h, GridPower, 4_000, 300_000);
    assert!(h.ch.state(h.now).closed.is_empty());
    assert_eq!(h.ch.state(h.now).permitted_ma, 16_000);
    assert_eq!(h.status(), EXTERNAL);
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
    h.command(Command::Resume).unwrap();
    feed(&mut h, GridPower, 4_000, 5_000);
    assert_eq!(h.count(from, "FE"), 1);
}

#[test]
fn scenario_restart_with_fallback_min_and_no_reading() {
    let mut h = stopped_by_the_house(Fallback::Min);
    assert!(crash(&mut h));
    let (start, from) = (h.nova_start_ms, h.sent.len());
    assert_eq!(h.shedding_cap_ma(), Some(6_000));
    h.advance(MIN_OFF_MS - 1);
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
    h.advance(60_000);
    assert_eq!(h.count(from, "FE"), 1);
    assert!(h.sent[h.index_of(from, "FE").unwrap()].at_ms >= start + MIN_OFF_MS);
    for _ in 0..60 {
        h.advance(10_000);
        assert_eq!(h.status(), ChargeStatus::Charging);
        assert_eq!(h.ctl.capacity_a, 6);
    }
}

#[test]
fn scenario_restart_with_fallback_stop_and_no_reading() {
    let mut h = stopped_by_shedding(16);
    assert!(crash(&mut h));
    let from = h.sent.len();
    for _ in 0..60 {
        assert_eq!(h.status(), by_nova(PauseCause::Gate), "at {}", h.now);
        h.advance(10_000);
    }
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
}
