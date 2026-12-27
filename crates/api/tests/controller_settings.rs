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
use charger_support::{by_nova, ChargerHarness, EXTERNAL, INSTALLER_MAX_MA};
use config::{ConfigManager, Step};
use evse_core::charger::{ChargeStatus, Command, EventKind, Mode, PauseCause, MIN_OFF_MS};
use link_support::{Cause, FakeController, FrontButton, Override};
use rapi::link::{Health, InstallerNotSent, InstallerOutcome, INSTALLER_SEND_WINDOW_MS};
use rapi::InstallerCommand;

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
                Step::Run(op) => config.done(now_ms, op.key(), true),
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
        assert_eq!(h.status(), EXTERNAL);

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
        assert_ne!(h.status(), EXTERNAL, "{frames}");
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
        // Not the sleep of a delay timer: a start into it is an external stop, as for any reboot.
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
            let external = |e: &EventKind| *e == EventKind::Status(EXTERNAL);
            assert!(!h.events[events..].iter().any(|e| external(&e.kind)));
            assert_eq!(h.count(0, "FR"), 1);
            if first == "FS" {
                assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova), "{context}");
            } else {
                assert_eq!(h.ctl.capacity_a, 16, "{context}");
            }
        }
    }
}

/// D13, "Stop at the charger's button": the controller forgets the stop, and with the boot lock off
/// it charges again. With the lock, Nova keeps it stopped.
#[test]
fn a_charge_stopped_at_the_button_can_resume_after_a_restart() {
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
        assert_eq!((h.ctl.state, h.status()), (0xFE, EXTERNAL));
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
        let expected = if boot_lock {
            (0x00, EXTERNAL)
        } else {
            (0x03, ChargeStatus::Charging)
        };
        assert_eq!((h.ctl.state, h.status()), expected, "lock {boot_lock}");
        assert_eq!(h.ctl.capacity_a, 16);
    }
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
