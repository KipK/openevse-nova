//! Changes `m3-cable-current-detection` and `m3-controller-installer-tools`, L1: an installer command from a logged-in session to the
//! controller. A real login gives the grant, the real `Charger` and its link write the command and
//! resync, against the fake controller. Here because only `api` can make a grant; the link alone is
//! tested in `rapi` (`src/link/installer_tests.rs`), the HTTP resource is not covered.
#[path = "../../evse-core/tests/charger_support/mod.rs"]
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use api::error::ApiError;
use api::guard::HostPolicy;
use api::installer_auth::{InstallerAuth, LoginStep, PinPoll};
use api::pin::STEP_ITERATIONS;
use api::route::{dispatch, Call, Request};
use charger_support::{by_nova, ChargerHarness, Grid, BY_USER, INSTALLER_MAX_MA};
use config::{ConfigManager, OpResult, Step};
use evse_core::charger::{
    ChargeStatus, Command, EventKind, Mode, PauseCause, MIN_LIMIT_MA, MIN_OFF_MS,
};
use evse_core::measurement::{Quantity, RawReading};
use evse_core::shedding::Settings;
use link_support::{is_installer_body, Cause, FakeController, FrontButton, Override};
use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use rapi::link::SafetyCheck;
use rapi::link::{Health, InstallerNotSent, InstallerOutcome, INSTALLER_SEND_WINDOW_MS};
use rapi::{InstallerCommand, ServiceLevel};
use std::cell::RefCell;

const PIN: &str = "482916";
const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[],
    extra_host_names: &[],
};
const ON: InstallerCommand = InstallerCommand::SetCableDetection(true);

fn post<'a>(path: &'a str, body: &'a str) -> Call<'a> {
    let request = Request {
        method: b"POST",
        path: path.as_bytes(),
        host: Some(b"nova-a1b2c3.local"),
        origin: None,
        content_type: Some(b"application/json"),
        authorization: None,
        query: &[],
        websocket_upgrade: false,
        body: body.as_bytes(),
    };
    dispatch(&POLICY, &request).expect("a route")
}

/// A unit whose PIN is set, and the header of a session opened at `now_ms`.
fn logged_in(now_ms: u64) -> (InstallerAuth, Vec<u8>) {
    let mut config = ConfigManager::load(&[], [1, 2, 3]);
    let mut auth = InstallerAuth::from_config(&config);
    let body = format!(r#"{{"new_pin":"{PIN}"}}"#);
    let Call::SetPin(gated) = post("/api/v1/auth/pin", &body) else {
        panic!("not the PIN route")
    };
    let claim = auth.set_pin(gated, None, now_ms, [7; 16], 1000);
    assert!(claim.is_ok());
    loop {
        match auth.poll_pin(now_ms, STEP_ITERATIONS) {
            PinPoll::Stage(credentials) => auth.staged(config.stage_credentials(credentials)),
            PinPoll::Done(_, result) => {
                result.expect("the PIN is written");
                break;
            }
            PinPoll::Idle | PinPoll::Yield => {}
        }
        while let Some(step) = config.poll_write(now_ms) {
            let done = match step {
                Step::History(op) => panic!("no history here: {op:?}"),
                Step::Certificate(op) => panic!("no certificate here: {op:?}"),
                Step::Run(op) => config.done(now_ms, op.key(), OpResult::unlatched(true)),
                Step::Report(completion) => Some(completion),
            };
            if let Some(completion) = done {
                auth.completed(completion);
            }
        }
    }
    let body = format!(r#"{{"pin":"{PIN}"}}"#);
    let Call::Login(gated) = post("/api/v1/auth/login", &body) else {
        panic!("not the login route")
    };
    let mut login = auth.begin_login(gated, now_ms).expect("admitted");
    loop {
        match auth.step_login(login, STEP_ITERATIONS, now_ms, || [9; 16]) {
            Ok(LoginStep::Pending(next)) => login = next,
            Ok(LoginStep::Session(token)) => {
                return (auth, format!("Bearer {}", token.as_str()).into_bytes());
            }
            Err(e) => panic!("{e:?}"),
        }
    }
}

fn submit(h: &mut ChargerHarness) -> Result<(), InstallerOutcome> {
    submit_command(h, ON)
}

fn submit_command(
    h: &mut ChargerHarness,
    command: InstallerCommand,
) -> Result<(), InstallerOutcome> {
    h.installer_writes = true;
    let (mut auth, header) = logged_in(h.now);
    let granted = auth
        .grant(command, Some(&header), h.now)
        .expect("a live session");
    granted.submit(&mut h.ch, h.now, h.now + INSTALLER_SEND_WINDOW_MS)
}

/// Submit the command and exchange frames up to its own, answered: the resync begins. Returns the
/// index of that frame.
fn write(h: &mut ChargerHarness) -> usize {
    submit(h).expect("accepted");
    let from = h.sent.len();
    while h.sent.len() == from || h.sent[h.sent.len() - 1].body != "FF P 1" {
        assert!(h.step(), "never written: {:?}", h.bodies_from(from));
    }
    assert_eq!(h.health(), Health::Syncing);
    h.sent.len() - 1
}

/// Nothing connected, `$AT` reports on, the front button left to the controller, past Nova's start
/// window.
fn idle(boot_lock: bool) -> ChargerHarness {
    let mut ctl = FakeController::idle_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = boot_lock;
    // A press can wake it: a wake may then be taken for a resume at the charger.
    ctl.button = FrontButton::Kept;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    h
}

fn plug_in(h: &mut ChargerHarness) -> Vec<u8> {
    h.ctl.awake_state = 0x03;
    h.ctl.at_line()
}

fn settle(h: &mut ChargerHarness) {
    h.pump();
    h.advance(5_000);
    assert_eq!(h.health(), Health::Up);
}

#[test]
fn a_session_turns_the_cable_detection_on() {
    let mut h = idle(true);
    let before = h.events.len();
    let from = h.sent.len();
    let at = write(&mut h);
    assert_eq!(h.bodies_from(from)[..2], ["GS", "FF P 1"]);
    assert_eq!(h.ch.take_installer_outcome(), None, "not read back yet");
    settle(&mut h);
    assert_eq!(h.sent[at + 1].body, "GV");
    let outcome = h.ch.take_installer_outcome();
    assert_eq!(outcome, Some(InstallerOutcome::Applied));
    assert_eq!(h.ch.take_installer_outcome(), None, "given once");
    assert_eq!(h.ch.link().snapshot().cable_detection(), Some(true));
    // Neither a cut nor a reboot for the user.
    assert!(!h.events[before..].iter().any(|e| matches!(
        e.kind,
        EventKind::ControllerRebooted { .. } | EventKind::HeartbeatMissed { .. }
    )));
    // Asked again: read again, and nothing to write.
    let from = h.sent.len();
    submit(&mut h).unwrap();
    h.pump();
    assert_eq!(h.bodies_from(from)[0], "GE");
    let again = h.ch.take_installer_outcome();
    assert_eq!(again, Some(InstallerOutcome::AlreadySet));
    assert_eq!(h.count(from, "FF P 1"), 0);
}

#[test]
fn a_session_that_ended_gives_no_grant() {
    let (mut auth, header) = logged_in(1_000);
    assert!(auth.grant(ON, Some(&header), 1_000).is_ok());
    auth.logout(Some(&header), 1_000).unwrap();
    let e = auth.grant(ON, Some(&header), 1_000).unwrap_err();
    assert_eq!(e, ApiError::Unauthorized);
}

#[test]
fn a_held_charger_takes_no_command() {
    let busy = Err(InstallerOutcome::NotSent(InstallerNotSent::Busy));
    let mut h = idle(true);
    h.hold_local_resume(true);
    assert_eq!(submit(&mut h), busy, "factory reset");
    h.hold_local_resume(false);
    h.hold_for_update(1);
    assert_eq!(submit(&mut h), busy, "firmware update");
    h.pump();
    assert_eq!(h.count(0, "FF P 1"), 0);
}

/// A hold that comes while the command waits stops it too.
#[test]
fn a_hold_after_the_request_stops_the_command() {
    let mut h = idle(true);
    submit(&mut h).unwrap();
    h.hold_local_resume(true);
    let outcome = h.ch.take_installer_outcome();
    let busy = InstallerOutcome::NotSent(InstallerNotSent::Busy);
    assert_eq!(outcome, Some(busy));
    assert_eq!(h.count(0, "FF P 1"), 0);
}

/// At each step of the resync up to its `$GS`: the plug-in is not taken for a stop at the charger.
#[test]
fn scenario_vehicle_plugged_in_while_asleep() {
    for frames in 0..5 {
        let mut h = idle(true);
        h.set_installer_max(0);
        h.advance(60_000);
        assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
        write(&mut h);
        for _ in 0..frames {
            assert!(h.step());
        }
        assert_eq!(h.health(), Health::Syncing, "{frames}");
        // A reading of its own: later than the `$GS` before the write.
        h.jump(5);
        let at = plug_in(&mut h);
        assert!(at.starts_with(b"$AT fe "));
        h.receive(&at);
        settle(&mut h);
        assert_eq!(h.status(), by_nova(PauseCause::Gate), "{frames}");
        h.set_installer_max(INSTALLER_MAX_MA);
        h.advance(180_000);
        assert_eq!((h.ctl.state, h.status()), (0x03, ChargeStatus::Charging));
    }
}

/// The resume is decided while the command is on the wire, then at each step of the resync: `$FE`
/// waits for its end, and the 0xFE read there is not a new stop.
#[test]
fn scenario_resume_just_before() {
    for frames in 0..6 {
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        ctl.button = FrontButton::Kept;
        let mut h = ChargerHarness::started(ctl, 16_000);
        h.advance(60_000);
        let stop = h.ctl.press_button(h.now, false);
        h.inject(&stop);
        h.ctl.awake_state = 0x01;
        let unplugged = h.ctl.at_line();
        h.inject(&unplugged);
        h.advance(MIN_OFF_MS + 5_000);
        assert_eq!(h.status(), BY_USER);

        submit(&mut h).unwrap();
        assert!(h.step(), "its `$GS`");
        let answer = h.send_one().expect("the command");
        let written = h.sent.len() - 1;
        assert_eq!(h.sent[written].body, "FF P 1");
        if frames == 0 {
            h.command(Command::Resume).unwrap();
            assert_eq!(h.sent.len(), written + 1, "nothing while it is in flight");
        }
        for chunk in answer {
            h.receive(&chunk);
        }
        if frames > 0 {
            for _ in 1..frames {
                assert!(h.step());
            }
            assert_eq!(h.health(), Health::Syncing, "{frames}");
            h.command(Command::Resume).unwrap();
        }
        settle(&mut h);
        assert_eq!(h.count(written, "FE"), 1, "{frames}");
        assert_ne!(h.status(), BY_USER, "{frames}");
        assert_eq!(h.ctl.state, 0x01);
    }
}

/// The controller restarts unseen during the write, its boot lock off: awake in A.
#[test]
fn scenario_pause_asked_by_the_user() {
    let mut h = idle(false);
    h.command(Command::Pause).unwrap();
    h.advance(5_000);
    let paused = h.status();
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    let written = write(&mut h);
    let _lost = h.ctl.reboot(h.now, 0x01);
    settle(&mut h);
    assert!(h.index_of(written, "FS").is_some());
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    assert_eq!(h.status(), paused, "the pause stays");
}

#[test]
fn scenario_restart_that_is_not_seen() {
    let mut h = idle(false);
    h.command(Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    h.advance(5_000);
    assert_eq!(h.ctl.capacity_a, 10);
    let written = write(&mut h);
    let _lost = h.ctl.reboot(h.now, 0x01);
    assert_ne!(h.ctl.capacity_a, 10, "the restart takes the stored value");
    settle(&mut h);
    assert!(h.index_of(written, "SC 10 V").is_some());
    assert_eq!(h.ctl.capacity_a, 10);
}

/// The write applied and its answer lost: read back, never written again.
#[test]
fn a_lost_answer_is_settled_by_the_value_read_back() {
    let mut h = idle(true);
    h.ctl.override_next("FF", Override::ReplyLost);
    submit(&mut h).unwrap();
    h.pump();
    h.advance(10_000);
    let outcome = h.ch.take_installer_outcome();
    assert_eq!(outcome, Some(InstallerOutcome::Applied));
    assert_eq!(h.count(0, "FF P 1"), 1);
    assert_eq!(h.health(), Health::Up);
}

// ---- `m3-controller-installer-tools` --------------------------------------------------------

/// Task 2.2: the bounds are those of the installer maximum when the frame leaves.
#[test]
fn an_installer_maximum_lowered_meanwhile_stops_the_maximum_of_the_controller() {
    let maximum = InstallerCommand::SetCurrentPersistent(20);
    let new = || {
        let mut ctl = FakeController::idle_v9();
        ctl.ge_flags = 0x0021;
        ctl.at_events = true;
        let mut h = ChargerHarness::started(ctl, 16_000);
        h.advance(60_000);
        h
    };
    let mut h = new();
    submit_command(&mut h, maximum).unwrap();
    h.pump();
    assert_eq!(
        h.ch.take_installer_outcome(),
        Some(InstallerOutcome::Applied)
    );
    let written = h.index_of(0, "SC 20").unwrap();
    assert_eq!(h.sent[written + 1].body, "SC 16 V");

    let mut h = new();
    submit_command(&mut h, maximum).unwrap();
    assert!(h.step(), "its `$GS`");
    h.set_installer_max(18_000);
    h.pump();
    let (min_a, max_a) = (6, 18);
    let refused = InstallerNotSent::OutOfRange { min_a, max_a };
    assert_eq!(
        h.ch.take_installer_outcome(),
        Some(InstallerOutcome::NotSent(refused))
    );
    assert_eq!(h.count(0, "SC 20"), 0);
}

/// Sends `$FR`, and returns its index.
fn restart(h: &mut ChargerHarness) -> usize {
    submit_command(h, InstallerCommand::RestartController).unwrap();
    h.pump();
    assert!(h.ch.controller_restarting());
    h.index_of(0, "FR").expect("a restart")
}

/// What a user did before, and the first command after `$AB`.
type SetUp = (fn(&mut ChargerHarness), &'static str);

/// Task 2.8: in Off, in a pause of the user, and in Normal with a vehicle that does not charge, for a
/// start longer than it takes to declare the link down.
#[test]
fn a_restart_changes_nothing_for_the_user() {
    let setups: [SetUp; 3] = [
        (
            |h| assert!(h.command(Command::SetMode(Mode::Off)).is_ok()),
            "FS",
        ),
        (|h| assert!(h.command(Command::Pause).is_ok()), "FS"),
        // 6 A for a link that was down, then the target.
        (|_| {}, "SC 6 V"),
    ];
    for (set_up, first) in setups {
        // Not the sleep of a delay timer: a start into it is held as a user pause, as for any reboot.
        for boot_lock in [true, false] {
            let mut h = idle(boot_lock);
            h.ctl.ev_flag = true;
            h.ctl.state = 0x02;
            h.ctl.awake_state = 0x02;
            let at = h.ctl.at_line();
            h.inject(&at);
            set_up(&mut h);
            h.advance(10_000);
            let before = h.status();
            let events = h.events.len();
            restart(&mut h);
            h.ctl.power_on(h.now);
            h.advance(14_000);
            assert_eq!(h.health(), Health::Down);
            assert!(h.ch.controller_restarting());
            let from = h.sent.len();
            // What a controller buffered while it started is run after its `$AB`.
            let start = h.ctl.finish_boot(h.now, false);
            h.inject(&start);
            assert_eq!(h.sent[from].body, first, "{before:?}");
            assert_eq!(
                h.ch.take_installer_outcome(),
                Some(InstallerOutcome::Applied)
            );
            h.advance(60_000);
            let context = format!("{before:?}, lock {boot_lock}");
            assert_eq!(h.status(), before, "{context}");
            let held = |e: &EventKind| *e == EventKind::Status(BY_USER);
            assert!(before == BY_USER || !h.events[events..].iter().any(|e| held(&e.kind)));
            assert_eq!(h.count(0, "FR"), 1);
            if first == "FS" {
                assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova), "{context}");
            } else {
                assert_eq!(h.ctl.capacity_a, 16, "{context}");
            }
        }
    }
}

/// D13, "Stop at the charger's button": the controller forgets the stop, Nova keeps it, with the boot
/// lock or without.
#[test]
fn a_charge_stopped_at_the_button_stays_stopped_after_a_restart() {
    for boot_lock in [false, true] {
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        ctl.ev_flag = true;
        ctl.boot_lock_enabled = boot_lock;
        ctl.button = FrontButton::Kept;
        let mut h = ChargerHarness::started(ctl, 16_000);
        h.advance(60_000);
        assert_eq!(h.status(), ChargeStatus::Charging);
        let stop = h.ctl.press_button(h.now, false);
        h.inject(&stop);
        h.advance(60_000);
        assert_eq!((h.ctl.state, h.status()), (0xFE, BY_USER));
        restart(&mut h);
        h.ctl.power_on(h.now);
        h.advance(5_000);
        let start = h.ctl.finish_boot(h.now, false);
        h.inject(&start);
        assert_eq!(
            h.ch.take_installer_outcome(),
            Some(InstallerOutcome::Applied)
        );
        h.advance(180_000);
        assert_eq!(
            (h.ctl.state, h.status()),
            (0xFE, BY_USER),
            "lock {boot_lock}"
        );
        assert_eq!(h.wakes_from(0).count(), 0);
    }
}

/// The boot lock goes in the pause, so the state tells that there is no vehicle.
#[test]
fn scenario_controller_restarted_a_minute_later() {
    let mut ctl = FakeController::idle_v9();
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(5_000);
    let start = h.ctl.boot(h.now, false);
    h.inject(&start);
    let settings = h.ch.settings();
    h.restart_nova(settings);
    h.advance(5_000);
    assert!(h.ctl.boot_locked);
    let maximum = InstallerCommand::SetCurrentPersistent(20);
    submit_command(&mut h, maximum).unwrap();
    h.pump();
    assert_eq!(
        h.ch.take_installer_outcome(),
        Some(InstallerOutcome::NotSent(InstallerNotSent::StateUnknown))
    );
    h.advance(60_000);
    submit_command(&mut h, maximum).unwrap();
    h.pump();
    assert_eq!(
        h.ch.take_installer_outcome(),
        Some(InstallerOutcome::Applied)
    );
    assert_eq!(h.count(0, "SC 20"), 1);
}

/// "Start not heard": the boot lock is off and every report of the start is lost. A wake read within
/// the 20 s is the start, not the button, which could end the pause on this controller.
#[test]
fn scenario_start_not_heard() {
    for (wake_after_ms, link_down) in [(1_000, false), (5_000, false), (14_000, true)] {
        let mut h = idle(false);
        h.ctl.ev_flag = true;
        h.ctl.state = 0x02;
        h.ctl.awake_state = 0x02;
        // The voltage would tell that it restarted, once synced.
        h.ctl.default_voltage_mv = h.ctl.voltage_mv;
        h.command(Command::Pause).unwrap();
        h.advance(10_000);
        let paused = h.status();
        assert_eq!(h.ctl.state, 0xFE);
        let restarted = restart(&mut h);
        h.ctl.mute = true;
        h.advance(wake_after_ms);
        assert_eq!(h.health() == Health::Down, link_down);
        let _lost = h.ctl.reboot(h.now, 0x02);
        h.ctl.mute = false;
        h.advance(5_000);
        assert!(h.index_of(restarted, "FS").is_some(), "{wake_after_ms}");
        assert_eq!(h.status(), paused, "{wake_after_ms}");
        h.advance(60_000);
        assert_eq!(h.status(), paused, "{wake_after_ms}");
        assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    }
}

/// The controller restarts unheard during a shedding pause, starts its charge, and is stopped at its
/// own button: only the report of that stop arrives, over a link that is down. It is held.
#[test]
fn a_stop_at_the_button_after_a_start_not_heard_is_a_user_pause() {
    let mut h = idle(false);
    shed_above_9_kw(&mut h);
    h.ctl.ev_flag = true;
    h.ctl.state = 0x03;
    h.ctl.awake_state = 0x03;
    read_house(&mut h, 12_000);
    h.advance(10_000);
    assert_eq!((h.ctl.state, h.status()), (0xFE, by_nova(PauseCause::Gate)));
    restart(&mut h);
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    assert!(h.ch.controller_restarting());
    let _lost = h.ctl.reboot(h.now, 0x03);
    let stop = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Button));
    h.receive(&stop);
    h.ctl.mute = false;
    let from = h.sent.len();
    for _ in 0..40 {
        read_house(&mut h, 1_000);
        h.advance(5_000);
    }
    assert_eq!((h.health(), h.status()), (Health::Up, BY_USER));
    assert_eq!(h.wakes_from(from).count(), 0);
}

// ---- random operations -----------------------------------------------------------------------

/// What happens around the commands.
#[derive(Clone, Copy, Debug)]
enum Around {
    Nothing,
    Pause,
    Resume,
    Mode(bool),
    Limit(u32),
    Gate(bool),
    /// The power of the house, against a load limit of 9 kW, if the load shedding is on.
    House(i32),
    /// At the charger's button, which this controller kept.
    Press,
    /// The vehicle comes, or leaves.
    Plug(bool),
}

#[derive(Clone, Debug)]
enum Op {
    Advance(u64),
    Around(Around),
    /// The command, `during` after `frames` more frames than its own (the resync), then the rest.
    Command {
        command: InstallerCommand,
        reply_lost: bool,
        frames: u8,
        during: Around,
    },
    /// The controller starts `start_ms` after the frame, `during` meanwhile.
    Restart {
        start_ms: u64,
        during: Around,
    },
    Cut(u64),
}

fn around() -> impl Strategy<Value = Around> {
    prop_oneof![
        1 => Just(Around::Nothing),
        2 => Just(Around::Pause),
        3 => Just(Around::Resume),
        2 => any::<bool>().prop_map(Around::Mode),
        2 => (6_000u32..=32_000).prop_map(Around::Limit),
        2 => any::<bool>().prop_map(Around::Gate),
        5 => prop::sample::select(Vec::from([1_000, 12_000])).prop_map(Around::House),
        2 => Just(Around::Press),
        4 => any::<bool>().prop_map(Around::Plug),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let mut commands = Vec::from([
        // The highest, as for the other service level: Nova puts its current back before it reads a
        // lower maximum, which the harness counts at once.
        InstallerCommand::SetCurrentPersistent(32),
        InstallerCommand::SetServiceLevel(ServiceLevel::L1),
        InstallerCommand::SetServiceLevel(ServiceLevel::L2),
        InstallerCommand::ResetFaultCounters,
    ]);
    for on in [false, true] {
        commands.push(InstallerCommand::SetCableDetection(on));
        commands.push(InstallerCommand::SetSafetyCheck(SafetyCheck::Ground, on));
        commands.push(InstallerCommand::SetSafetyCheck(SafetyCheck::BootLock, on));
    }
    let command = prop::sample::select(commands);
    prop_oneof![
        3 => (0u64..20_000).prop_map(Op::Advance),
        2 => (60_000u64..100_000).prop_map(Op::Advance),
        6 => around().prop_map(Op::Around),
        15 => (command, prop::bool::weighted(0.2), 0u8..8, around()).prop_map(
            |(command, reply_lost, frames, during)| Op::Command {
                command,
                reply_lost,
                frames,
                during,
            }
        ),
        2 => (1_000u64..19_000, around())
            .prop_map(|(start_ms, during)| Op::Restart { start_ms, during }),
        1 => (0u64..20_000).prop_map(Op::Cut),
    ]
}

fn shed_above_9_kw(h: &mut ChargerHarness) {
    h.grid = Some(Grid::new(Settings {
        enabled: true,
        power_limit_w: 9_000,
        rise_filter_s: 0,
        ..Settings::DISABLED
    }));
    read_house(h, 1_000);
}

/// The next control turn reads `power_w` from the grid meter.
fn read_house(h: &mut ChargerHarness, power_w: i32) {
    let reading = RawReading::live(Ok(power_w * 1_000), h.now);
    if let Some(grid) = &mut h.grid {
        grid.readings[Quantity::GridPower.index()] = Some(reading);
    }
}

/// At its own time: the harness orders a stop and a resume by their millisecond.
fn happen(h: &mut ChargerHarness, what: Around) {
    h.now += 1;
    match what {
        Around::Nothing => {}
        Around::Pause => _ = h.command(Command::Pause),
        Around::Resume => _ = h.command(Command::Resume),
        Around::Mode(off) => {
            let mode = if off { Mode::Off } else { Mode::Normal };
            _ = h.command(Command::SetMode(mode));
        }
        Around::Limit(limit_ma) => _ = h.command(Command::SetPermanentLimit { limit_ma }),
        Around::Gate(open) => h.set_installer_max(if open { INSTALLER_MAX_MA } else { 0 }),
        Around::House(power_w) => read_house(h, power_w),
        // Its boot loop, or its POST, does neither.
        _ if h.ctl.boot_locked || h.ctl.in_post() => {}
        Around::Press => {
            let at = h.ctl.press_button(h.now, false);
            h.inject(&at);
        }
        Around::Plug(plugged) => {
            h.ctl.awake_state = if plugged { 0x03 } else { 0x01 };
            if matches!(h.ctl.state, 0x01..=0x03) {
                h.ctl.state = h.ctl.awake_state;
            }
            let at = h.ctl.at_line();
            h.inject(&at);
        }
    }
}

#[derive(Default)]
struct Reached {
    plug_while_asleep: bool,
    press: bool,
    pause: bool,
    shed: bool,
    start: bool,
    undone_press: Option<UndonePress>,
    /// When the last command and its lines were through.
    command_ms: Option<u64>,
}

/// A command with a lost reply is synced again within 2 s, and Nova reads the state 5 s later at the
/// latest: until then it does not take a wake for a press.
const PRESS_UNDONE_MS: u64 = 7_000;

impl Reached {
    /// Before `what` happens.
    fn note_press(&mut self, h: &ChargerHarness, what: Around) {
        let wakes = matches!(what, Around::Press) && h.ctl.state == 0xFE;
        if wakes && h.user_pause_truth().is_some() {
            self.undone_press = Some(UndonePress {
                transitions: h.ctl.transitions.len(),
                pauses: h.pauses.len(),
                resumes: h.resumes.len(),
            });
        }
    }
}

/// A press ended a user pause before Nova confirmed the pause again after a command: Nova undoes the
/// wake, as during a cut, and goes on with the pause.
struct UndonePress {
    /// Before the press.
    transitions: usize,
    pauses: usize,
    resumes: usize,
}

impl UndonePress {
    /// Nova's `$FS` followed the wake, and nothing replaced that pause since: no resume, no other pause,
    /// no sleep but Nova's, which it asks for again after a restart of the controller.
    fn holds(&self, h: &ChargerHarness) -> bool {
        let mut sleeps = h.ctl.transitions[self.transitions..]
            .iter()
            .filter(|t| t.to == 0xFE)
            .peekable();
        sleeps.peek().is_some()
            && sleeps.all(|t| t.cause == Cause::Nova)
            && (h.pauses.len(), h.resumes.len()) == (self.pauses, self.resumes)
    }
}

fn apply(h: &mut ChargerHarness, op: Op, reached: &mut Reached) {
    match op {
        Op::Advance(ms) => h.advance(ms),
        Op::Around(what) => {
            let after_command = |ms| h.now < ms + PRESS_UNDONE_MS;
            if reached.command_ms.is_some_and(after_command) {
                reached.note_press(h, what);
            }
            happen(h, what);
        }
        Op::Command {
            command,
            reply_lost,
            frames,
            during,
        } => {
            let from = h.sent.len();
            if submit_command(h, command).is_ok() {
                // Up to its frame, if it leaves.
                while h.sent[from..].iter().all(|s| !is_installer_body(&s.body)) {
                    if reply_lost && h.sent[from..].iter().any(|s| s.body == "GS") {
                        for name in ["FF", "SL", "FC"] {
                            h.ctl.override_next(name, Override::ReplyLost);
                        }
                    }
                    if !h.step() {
                        break;
                    }
                }
                h.ctl.clear_overrides();
                for _ in 0..frames {
                    h.step();
                }
            }
            if h.health() == Health::Syncing {
                reached.plug_while_asleep |=
                    matches!(during, Around::Plug(_)) && h.ctl.state == 0xFE;
                reached.press |= matches!(during, Around::Press);
                reached.pause |= matches!(during, Around::Pause);
                reached.shed |= h.grid.is_some() && matches!(during, Around::House(12_000));
            }
            reached.note_press(h, during);
            happen(h, during);
            h.pump();
            reached.command_ms = Some(h.now);
        }
        Op::Restart { start_ms, during } => {
            let from = h.sent.len();
            if submit_command(h, InstallerCommand::RestartController).is_err() {
                return;
            }
            h.pump();
            if h.count(from, "FR") == 0 {
                return;
            }
            h.advance(1_000);
            reached.start = true;
            h.ctl.power_on(h.now);
            happen(h, during);
            h.advance(start_ms - 1_000);
            let start = h.ctl.finish_boot(h.now, false);
            h.inject(&start);
        }
        Op::Cut(ms) => {
            h.ctl.mute = true;
            h.advance(ms);
            h.ctl.mute = false;
            // Nothing happens at the charger before the line is back: an `$AT` of a sleeping
            // controller is then taken for a stop, by design.
            h.advance(10_000);
        }
    }
}

/// A press put the controller to sleep, and it was not active since.
fn pressed_asleep(h: &ChargerHarness) -> bool {
    let changes = h.ctl.transitions.iter().rev();
    changes
        .take_while(|t| !matches!(t.to, 0x01..=0x03))
        .any(|t| t.to == 0xFE && t.cause == Cause::Button)
}

/// Cases where something came in the resync of an installer command, or in the start it asked for.
#[derive(Debug, Default)]
struct Seen {
    cases: u32,
    plug_while_asleep: u32,
    press: u32,
    pause: u32,
    shed: u32,
    start: u32,
}

/// Change `m5-unseen-wake-keeps-pause`: right after a command, a press at the charger ends no pause.
/// The next one does, and so does a first press once Nova has read the state again.
#[test]
fn scenario_press_right_after_an_installer_command() {
    for (reply_lost, wait_ms, undone) in [
        (false, 1_000, true),
        (true, 3_000, true),
        (false, PRESS_UNDONE_MS, false),
        (true, PRESS_UNDONE_MS, false),
    ] {
        let mut h = idle(false);
        let mut reached = Reached::default();
        happen(&mut h, Around::Pause);
        h.advance(30_000);
        let command = InstallerCommand::SetServiceLevel(ServiceLevel::L1);
        let op = Op::Command {
            command,
            reply_lost,
            frames: 0,
            during: Around::Nothing,
        };
        apply(&mut h, op, &mut reached);
        h.advance(wait_ms);
        happen(&mut h, Around::Press);
        h.advance(12_000);
        assert_eq!(h.status() == BY_USER, undone, "{reply_lost} {wait_ms}");
        if undone {
            assert_eq!(h.ctl.state, 0xFE);
            happen(&mut h, Around::Press);
            h.advance(12_000);
            assert_ne!(h.status(), BY_USER);
        }
    }
}

fn run(boot_lock: bool, shed: bool, ops: Vec<Op>, seen: &mut Seen) -> Result<(), TestCaseError> {
    let mut h = idle(boot_lock);
    if shed {
        shed_above_9_kw(&mut h);
    }
    h.ctl.ev_flag = true;
    h.ctl.other_level_max_a = 32;
    let mut reached = Reached::default();
    for op in ops {
        let context = format!("{op:?}");
        // The meter goes on: too old, its reading would stop the charge.
        if let Some(grid) = &mut h.grid {
            let reading = &mut grid.readings[Quantity::GridPower.index()];
            *reading = reading
                .and_then(|r| r.value_milli().ok())
                .map(|v| RawReading::live(Ok(v), h.now));
        }
        apply(&mut h, op, &mut reached);
        // Nova reads the state it caused. A wake taken back before that would count as a stop at the
        // charger: the careful side.
        h.advance(6_000);
        h.advance_until(6_000, |h| h.status() != by_nova(PauseCause::Resuming));
        prop_assert!(
            h.status() != BY_USER
                || h.user_pause_truth().is_some()
                || pressed_asleep(&h)
                || reached.undone_press.as_ref().is_some_and(|p| p.holds(&h)),
            "a pause that nobody asked for, after {}",
            context
        );
    }
    h.advance(30_000);
    prop_assert_eq!(h.health(), Health::Up);
    let shedding_ma = h.shedding_cap_ma().unwrap_or(u32::MAX);
    let bound_ma = h.current_bound_ma().min(shedding_ma);
    let must_stop = h.mode_off || bound_ma < MIN_LIMIT_MA || h.user_pause_truth().is_some();
    let state = h.ctl.state;
    prop_assert!(
        !(must_stop && matches!(state, 0x02 | 0x03)),
        "{:?}",
        h.status()
    );
    prop_assert!(state != 0x03 || u32::from(h.ctl.capacity_a) * 1000 <= bound_ma);
    seen.cases += 1;
    seen.plug_while_asleep += u32::from(reached.plug_while_asleep);
    seen.press += u32::from(reached.press);
    seen.pause += u32::from(reached.pause);
    seen.shed += u32::from(reached.shed);
    seen.start += u32::from(reached.start);
    Ok(())
}

/// Commands of the installer among everything else: a pause of the user, a stop at the charger, the
/// minimum off time and the limits hold across the resync. The harness judges each frame on what
/// the fake controller did; [`run`] adds the stop that Nova shows, and the end.
#[test]
fn scenario_installer_commands_among_random_operations() {
    let seen = RefCell::new(Seen::default());
    let mut runner = TestRunner::new(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let ops = prop::collection::vec(op(), 1..40);
    let result = runner.run(
        &(any::<bool>(), any::<bool>(), ops),
        |(boot_lock, shed, ops)| run(boot_lock, shed, ops, &mut seen.borrow_mut()),
    );
    if let Err(e) = result {
        panic!("{e}");
    }
    // Well under the shares over 5 000 cases: 20.7, 13.4, 13.4, 8.5 and 64.6 %.
    let s = seen.into_inner();
    let reached = |n: u32, min_percent: u32| n * 100 >= s.cases * min_percent;
    assert!(
        reached(s.plug_while_asleep, 5)
            && reached(s.press, 3)
            && reached(s.pause, 3)
            && reached(s.shed, 1)
            && reached(s.start, 30),
        "{s:?}"
    );
}
