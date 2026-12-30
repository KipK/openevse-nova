//! Change `m3-controller-installer-tools`, tasks 2.1 to 2.7: the commands added to the installer path,
//! against the fake controller. The harness judges every frame by its own copy of the rules
//! (`check_installer_frame`, `check_put_back`). L1.
use super::link_support::{installer_body, installer_may_write, may_restart, Cause};
use super::*;
use crate::link::CheckState;
use crate::link::SafetyCheck::{
    BootLock, Diode, GfiSelfTest, Ground, OverCurrent, Temperature, Vent,
};
use std::format;
use InstallerCommand::*;

const LEVEL_1: InstallerCommand = SetServiceLevel(ServiceLevel::L1);
const LEVEL_2: InstallerCommand = SetServiceLevel(ServiceLevel::L2);
/// `$GE` flags: level 2, set and not found by detection.
const LEVEL_2_SET: u16 = 0x0021;
const RELAY_CHECK_OFF: u16 = 0x0010;
const PAUSED: Option<TargetKind> = Some(TargetKind::Pause);
/// `$GS` flags: a hard fault, the relay on, a ground fault since the start.
const FAULT: u16 = 0x0002;
const RELAY_ON: u16 = 0x0040;
const TRIPPED: u16 = 0x0080;
/// The delay timer of the controller is set.
const TIMER: u16 = 0x1000;

const CHECKS: [(SafetyCheck, u16); 8] = [
    (Diode, 0x0002),
    (Vent, 0x0004),
    (Ground, 0x0008),
    (SafetyCheck::StuckRelay, 0x0010),
    (GfiSelfTest, 0x0200),
    (Temperature, 0x0400),
    (BootLock, 0x2000),
    (OverCurrent, 0x4000),
];

const fn calibration(scale: i32, offset_ma: i32) -> InstallerCommand {
    SetCalibration { scale, offset_ma }
}

fn run(current_a: u8) -> TargetKind {
    let start = Start::Unlock;
    TargetKind::Run { current_a, start }
}

fn limits(installer_max_a: u32, permitted_a: u32) -> ConsoleLimits {
    ConsoleLimits {
        ceiling_ma: installer_max_a * 1000,
        permitted_ma: permitted_a * 1000,
        installer_max_ma: installer_max_a * 1000,
        ..ConsoleLimits::default()
    }
}

/// Synced on a level 2 supply with a kept maximum of 16 A, commissioned at 32 A, `core` applied,
/// nothing due for a while.
fn ready_as(core: TargetKind, change: impl FnOnce(&mut FakeController)) -> Harness {
    ready_with(LinkConfig::default(), core, change)
}

fn ready_with(
    config: LinkConfig,
    core: TargetKind,
    change: impl FnOnce(&mut FakeController),
) -> Harness {
    let mut ctl = FakeController::idle_v9();
    ctl.ge_flags = LEVEL_2_SET;
    ctl.eeprom_max_a = 16;
    ctl.capacity_a = 16;
    change(&mut ctl);
    let mut h = Harness::new(config, ctl);
    h.core = Some(core);
    h.set_console_limits(limits(32, 16));
    h.start();
    h.advance(3500);
    assert_eq!(h.link.health(), Health::Up);
    h
}

fn ready(change: impl FnOnce(&mut FakeController)) -> Harness {
    ready_as(RUN_16, change)
}

fn asleep(change: impl FnOnce(&mut FakeController)) -> Harness {
    let h = ready_as(TargetKind::Pause, change);
    assert_eq!(h.ctl.state, 0xFE);
    h
}

fn sent(h: &Harness, body: &str) -> usize {
    h.bodies().iter().filter(|b| **b == body).count()
}

/// Submits `command`; the frames sent for it and after it at once.
fn frames(h: &mut Harness, command: InstallerCommand) -> Vec<String> {
    let from = h.sent.len();
    assert_eq!(submit(h, command), Ok(()), "{command:?}");
    let bodies = h.bodies_from(from);
    bodies.into_iter().map(String::from).collect()
}

fn reboots(h: &Harness) -> usize {
    let rebooted = |e: &LinkEvent| matches!(e, LinkEvent::ControllerRebooted { .. });
    h.events.iter().filter(|e| rebooted(&e.event)).count()
}

/// The `$NK` or `$OK` lines of the controller in `flags` for a `$GS`.
fn answer_state(h: &mut Harness, state: u8, vflags: u16) {
    let _answer = h.send_one().expect("a GS");
    let last = h.sent.last().unwrap();
    assert_eq!(last.body, "GS");
    let seq = last.seq;
    // A lock shown again after it was seen released is a reboot: this controller never had it off.
    h.link.boot.lock_released_seen = false;
    h.receive(&line(&format!(
        "OK {state:02x} 0 01 {vflags:04x} :{seq:02X}"
    )));
}

// ---- 2.1: commands and frames --------------------------------------------------------------

/// Spec "Commands of the installer path": each one is carried, once, and read back.
#[test]
fn scenario_every_command_is_written_once_and_read_back() {
    let mut commands = Vec::from([
        (SetCurrentPersistent(24), "SC 24"),
        (SetHardwareMax(40), "SC 40 M"),
        (LEVEL_1, "SL 1"),
        (calibration(-1, 2), "SA -1 2"),
        (SetDisplayType(DisplayType::Monochrome), "S0 0"),
        (ResetFaultCounters, "FC"),
        (ON, "FF P 1"),
        (SetSafetyCheck(Ground, false), "FF G 0"),
    ]);
    for (check, _) in CHECKS {
        commands.push((SetSafetyCheck(check, false), ""));
    }
    for (command, body) in commands {
        let body = if body.is_empty() {
            installer_body(command)
        } else {
            body.into()
        };
        let mut h = asleep(|c| c.fault_counts = [1, 0, 2]);
        submit(&mut h, command).unwrap();
        assert_eq!(outcome(&h), Some(Applied), "{command:?}");
        h.advance(30_000);
        assert_eq!(sent(&h, &body), 1, "{command:?}");
        assert_eq!(reboots(&h), 0, "{command:?}");
        assert_eq!(h.installer_outcomes.len(), 1);
    }
    let mut h = ready(|c| c.ge_flags = LEVEL_2_SET | 0x0100);
    submit(&mut h, SetDisplayType(DisplayType::Colour)).unwrap();
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(sent(&h, "S0 1"), 1);
}

/// Both directions of the eight checks, with every other flag left as it is.
#[test]
fn scenario_eight_checks_in_both_directions() {
    for (check, bit) in CHECKS {
        for on in [false, true] {
            let before = LEVEL_2_SET | if on { bit } else { 0 };
            let mut h = ready(|c| {
                c.ge_flags = before;
                c.boot_lock_enabled = check != BootLock || !on;
            });
            submit(&mut h, SetSafetyCheck(check, on)).unwrap();
            assert_eq!(outcome(&h), Some(Applied), "{check:?} {on}");
            assert_eq!(h.ctl.ge_flags, before ^ bit, "{check:?} {on}");
        }
    }
}

/// Spec "Controller where one flag holds two checks": both go off and on together, and Nova says so.
#[test]
fn scenario_two_checks_on_one_flag() {
    for (written, body) in [(OverCurrent, "FF O"), (Temperature, "FF T")] {
        let mut h = ready(|c| c.shared_over_current = true);
        for (on, state) in [(false, CheckState::Off), (true, CheckState::On)] {
            submit(&mut h, SetSafetyCheck(written, on)).unwrap();
            assert_eq!(outcome(&h), Some(Applied), "{written:?} {on}");
            assert_eq!(sent(&h, &format!("{body} {}", u8::from(on))), 1);
            for check in [OverCurrent, Temperature] {
                let shown = h.link.snapshot().check_state(check);
                assert_eq!(shown, state, "{written:?} {on}: {check:?}");
            }
            h.advance(3500);
        }
    }
}

/// With two flags, both set: the over-current check is not shown on before the other one is.
#[test]
fn over_current_check_is_seen_on_only_with_the_temperature_check() {
    let mut h = ready(|c| c.ge_flags = LEVEL_2_SET | 0x4400);
    submit(&mut h, SetSafetyCheck(OverCurrent, true)).unwrap();
    assert_eq!(outcome(&h), Some(Refused));
    let shown = |h: &Harness| h.link.snapshot().check_state(OverCurrent);
    assert_eq!(
        (h.ctl.ge_flags, shown(&h)),
        (LEVEL_2_SET | 0x0400, CheckState::Off)
    );
    h.advance(3500);
    submit(&mut h, SetSafetyCheck(Temperature, true)).unwrap();
    assert_eq!((outcome(&h), shown(&h)), (Some(Applied), CheckState::On));
}

/// "Current out of range": also with a grant that is over, and a charger that is held.
#[test]
fn scenario_a_command_that_cannot_be_encoded_is_invalid() {
    for command in [
        SetCurrentPersistent(5),
        SetCurrentPersistent(0),
        SetHardwareMax(5),
        calibration(32_768, 0),
        calibration(0, -32_769),
    ] {
        let mut h = ready(|_| {});
        let from = h.sent.len();
        for expires_ms in [h.now + 10_000, h.now] {
            assert_eq!(
                h.installer(command, test_grant(expires_ms)),
                Err(NotSent(Invalid)),
                "{command:?}"
            );
        }
        assert!(h.bodies_from(from).is_empty());
    }
}

fn any_command() -> impl Strategy<Value = InstallerCommand> {
    let check = prop::sample::select(CHECKS.map(|(check, _)| check).to_vec());
    let edge = || {
        prop_oneof![
            any::<i32>(),
            -400..400,
            Just(-32_768),
            Just(32_767),
            Just(32_768)
        ]
    };
    prop_oneof![
        any::<u8>().prop_map(SetCurrentPersistent),
        any::<u8>().prop_map(SetHardwareMax),
        Just(HeartbeatAck),
        any::<bool>().prop_map(SetCableDetection),
        (check, any::<bool>()).prop_map(|(check, on)| SetSafetyCheck(check, on)),
        prop::sample::select(Vec::from([LEVEL_1, LEVEL_2])),
        (edge(), edge()).prop_map(|(scale, offset_ma)| calibration(scale, offset_ma)),
        prop::sample::select(Vec::from([DisplayType::Monochrome, DisplayType::Colour]))
            .prop_map(SetDisplayType),
        Just(ResetFaultCounters),
        Just(RestartController),
    ]
}

proptest! {
    /// "Forbidden command": whatever is asked, only the frames of the list are written.
    #[test]
    fn scenario_forbidden_command(commands in prop::collection::vec(any_command(), 1..12)) {
        let mut h = ready(|c| c.fault_counts = [1, 1, 1]);
        for command in commands {
            let _ = submit(&mut h, command);
            h.advance(2_500);
        }
        let allowed = |b: &str| {
            let t: Vec<&str> = b.split(' ').collect();
            match t[..] {
                ["SC", _] | ["SC", _, "M" | "V"] | ["SL", "1" | "2"] | ["S0", "0" | "1"] => true,
                ["FF", letter, "0" | "1"] => "PDVGRFTOLB".contains(letter),
                ["SA", s, o] => [s, o].iter().all(|n| n.parse::<i16>().is_ok()),
                ["SY"] | ["SY", "30", "6"] => true,
                ["FC" | "FR" | "FS" | "SB"] | ["SV", _] => true,
                [read] => read.len() == 2 && read.starts_with('G'),
                _ => false,
            }
        };
        for body in h.bodies() {
            prop_assert!(allowed(body), "{}", body);
        }
    }
}

/// "Boot-lock feature on v8.2", and what else a controller does not have.
#[test]
fn scenario_boot_lock_feature_on_v8_2() {
    let not_offered = |version: &'static str, command| {
        let mut h = ready(|c| c.version = version);
        let from = h.sent.len();
        let refused = submit(&mut h, command) == Err(NotSent(NotOffered));
        assert!(!refused || h.bodies_from(from).is_empty());
        refused
    };
    for on in [false, true] {
        for check in [BootLock, OverCurrent] {
            assert!(not_offered("8.2.3.T2", SetSafetyCheck(check, on)));
        }
        for check in [Ground, GfiSelfTest] {
            assert!(!not_offered("8.2.3.T2", SetSafetyCheck(check, on)));
        }
    }
    // `$FC` from generation 9 on (D6).
    for (version, refused) in [
        ("8.2.3.T2", true),
        ("10.0.0", false),
        ("garbage", true),
        ("9.0.0.core", false),
        ("9.1.2", false),
    ] {
        assert_eq!(
            not_offered(version, ResetFaultCounters),
            refused,
            "{version}"
        );
    }
    let mut h = ready(|c| c.absent = Vec::from(["GA"]));
    assert_eq!(
        submit(&mut h, calibration(1, 1)),
        Err(NotSent(NotOffered)),
        "not read"
    );
}

// ---- 2.2: the maximum of the controller ----------------------------------------------------

#[test]
fn scenario_persistent_maximum() {
    let mut h = ready(|_| {});
    let bodies = frames(&mut h, SetCurrentPersistent(32));
    assert_eq!(bodies[..3], ["GS", "SC 32", "SC 16 V"]);
    assert_eq!(bodies[3..9], RESYNC);
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!((h.ctl.eeprom_max_a, h.ctl.capacity_a), (32, 16));
    h.advance(30_000);
    assert_eq!(sent(&h, "SC 32"), 1);
}

/// 9.4.3 takes a `$SC <n> V` above the maximum just written: nothing but Nova keeps it below.
#[test]
fn scenario_maximum_lowered() {
    let run_32 = TargetKind::Run {
        current_a: 32,
        start: Start::Unlock,
    };
    for version in ["9.0.0.core", "9.4.3.core.lcd"] {
        for lost in [false, true] {
            let mut h = ready_as(run_32, |c| {
                c.version = version;
                c.eeprom_max_a = 32;
                c.capacity_a = 32;
            });
            assert_eq!(h.ctl.capacity_a, 32);
            h.set_console_limits(limits(32, 32));
            accept(&mut h, SetCurrentPersistent(16));
            exchange(&mut h, "GS");
            if lost {
                h.ctl.override_next("SC", Override::ReplyLost);
            }
            assert!(h.step());
            h.now += if lost { 2000 } else { 0 };
            for _ in 0..9 {
                h.drain_events();
                h.step();
                assert_eq!(h.ctl.capacity_a, 16, "{version}, lost: {lost}");
            }
            let from = h.bodies().iter().position(|b| *b == "SC 16").unwrap();
            assert_eq!(h.bodies_from(from)[1], "SC 16 V");
        }
    }
}

#[test]
fn scenario_reply_to_the_maximum_lost() {
    let mut h = ready(|_| {});
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    h.ctl.override_next("SC", Override::ReplyLost);
    exchange(&mut h, "SC 32");
    assert_eq!(h.ctl.capacity_a, 32);
    h.ctl.state = 0x03;
    h.advance(1999);
    assert_eq!(h.sent.last().unwrap().body, "SC 32");
    h.advance(1);
    let from = h.bodies().iter().position(|b| *b == "SC 32").unwrap();
    assert_eq!(h.bodies_from(from)[1], "SC 16 V");
    assert_eq!(h.bodies_from(from)[2..8], RESYNC);
    assert_eq!(h.ctl.capacity_a, 16);
    assert_eq!(outcome(&h), Some(Applied));
}

/// A vehicle that charges from any step of the resync on draws the current of Nova, not the new
/// maximum: the reply of the write answered, then lost.
#[test]
fn a_vehicle_plugged_in_at_any_step_of_the_resync_gets_the_current_of_nova() {
    let variants = [(false, false), (false, true), (true, false), (true, true)];
    for (lost, reported) in variants {
        for plugged_after in 0..9 {
            for (command, core) in [
                (SetCurrentPersistent(32), RUN_16),
                (LEVEL_1, TargetKind::Pause),
            ] {
                let mut h = ready_as(core, |c| c.other_level_max_a = 32);
                accept(&mut h, command);
                exchange(&mut h, "GS");
                if lost {
                    let name = if command == LEVEL_1 { "SL" } else { "SC" };
                    h.ctl.override_next(name, Override::ReplyLost);
                }
                assert!(h.step());
                assert_eq!(h.ctl.capacity_a, 32, "applied at once");
                h.now += if lost { 2000 } else { 0 };
                for frame in 0..9 {
                    if frame == plugged_after {
                        h.ctl.state = if core == RUN_16 { 0x03 } else { h.ctl.state };
                        h.ctl.awake_state = 0x03;
                        if reported {
                            let at = h.ctl.at_line();
                            h.receive(&at);
                        }
                    }
                    h.drain_events();
                    h.step();
                    assert_eq!(h.ctl.capacity_a, 16, "{command:?}, frame {frame} after it");
                }
                h.pump();
                assert_eq!(reboots(&h), 0);
            }
        }
    }
}

#[test]
fn scenario_service_level() {
    let mut h = asleep(|c| c.ge_flags = 0x0020);
    let bodies = frames(&mut h, LEVEL_2);
    assert_eq!(bodies[..3], ["GS", "SL 2", "SC 16 V"]);
    assert_eq!(bodies[3..9], RESYNC);
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(h.ctl.ge_flags, LEVEL_2_SET);
}

/// The permitted current falls to 10 A while the write is in flight: before it, Nova would have
/// lowered the 16 A of the controller first.
#[test]
fn scenario_during_a_pause() {
    let mut h = asleep(|_| {});
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    let from = h.sent.len();
    let answer = h.send_one().expect("the write").concat();
    h.set_console_limits(limits(32, 10));
    h.receive(&answer);
    h.pump();
    let bodies = h.bodies_from(from);
    assert_eq!(bodies[..2], ["SC 32", "SC 10 V"]);
    // The pause itself is applied again after the resync, as after every installer command.
    assert_eq!(bodies[2..8], RESYNC);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0xFE, 10));

    // At or above the current read, that one.
    let mut h = asleep(|_| {});
    h.set_console_limits(limits(32, 32));
    assert_eq!(frames(&mut h, SetCurrentPersistent(32))[2], "SC 16 V");
}

/// The controller reports its new current before it answers: the current that goes back is the one
/// read before the write.
#[test]
fn the_current_that_goes_back_is_the_one_before_the_write() {
    let mut h = asleep(|c| {
        c.at_events = true;
        c.at_before_reply = true;
    });
    h.set_console_limits(limits(32, 32));
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    exchange(&mut h, "SC 32");
    assert_eq!(h.link.snapshot().capacity_a.unwrap().value, 32, "reported");
    exchange(&mut h, "SC 16 V");
}

/// Nova does not know the current of the controller: 6 A, not the target.
#[test]
fn an_unknown_current_goes_back_at_6_a() {
    let mut h = ready(|_| {});
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    h.link.boot.capacity_a = None;
    exchange(&mut h, "SC 32");
    exchange(&mut h, "SC 6 V");
}

/// A pause, and the charger has not handed the permitted current in yet.
#[test]
fn a_pause_without_a_permitted_current_gives_6_a() {
    let mut ctl = FakeController::idle_v9();
    ctl.ge_flags = LEVEL_2_SET;
    let mut h = Harness::started(ctl, PAUSED);
    h.advance(3500);
    assert_eq!((h.ctl.state, h.link.effective_cap_a()), (0xFE, None));
    assert!(h.ctl.capacity_a > 6);
    assert_eq!(frames(&mut h, LEVEL_1)[..3], ["GS", "SL 1", "SC 6 V"]);
}

#[test]
fn scenario_stale_target() {
    let mut h = ready(|_| {});
    h.core = None;
    h.advance_until(20_000, |h| h.ctl.capacity_a == 6);
    h.ctl.capacity_a = 16;
    h.link.boot.capacity_a = Some(16);
    accept(&mut h, SetCurrentPersistent(32));
    h.pump();
    let from = h.bodies().iter().position(|b| *b == "SC 32").unwrap();
    assert_eq!(h.bodies_from(from)[1], "SC 6 V");
}

/// It becomes stale while the write waits for an answer that never comes.
#[test]
fn a_target_that_gets_stale_during_the_write_gives_6_a() {
    let mut h = ready(|_| {});
    let ttl_ms = u64::from(h.link.config().target_ttl_ms);
    h.core = None;
    h.set_target(RUN_16);
    h.advance(ttl_ms - 1000);
    h.ctl.override_next("SC", Override::ReplyLost);
    accept(&mut h, SetCurrentPersistent(32));
    h.pump();
    h.advance(2000);
    let from = h.bodies().iter().position(|b| *b == "SC 32").unwrap();
    assert_eq!(h.bodies_from(from)[1], "SC 6 V");
}

#[test]
fn scenario_reduced_by_heat() {
    let mut h = ready_as(run(32), |c| c.eeprom_max_a = 32);
    h.set_console_limits(limits(40, 32));
    h.advance(2000);
    assert_eq!(h.ctl.capacity_a, 32);
    // As `$AT` reports it.
    h.ctl.capacity_a = 16;
    h.ctl.too_hot = true;
    let at = h.ctl.at_line();
    h.inject(&at);
    h.advance(1000);
    assert_eq!(h.ctl.capacity_a, 16);
    h.ctl.too_hot = false;
    submit(&mut h, SetCurrentPersistent(36)).unwrap();
    let from = h.bodies().iter().position(|b| *b == "SC 36").unwrap();
    assert_eq!(h.bodies_from(from)[1], "SC 16 V");
}

#[test]
fn scenario_permitted_current_lowered_meanwhile() {
    let mut h = ready(|_| {});
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    let answer = h.send_one().expect("the write").concat();
    assert_eq!(h.sent.last().unwrap().body, "SC 32");
    h.set_console_limits(limits(32, 8));
    h.receive(&answer);
    exchange(&mut h, "SC 8 V");
    exchange(&mut h, "GV");
}

#[test]
fn scenario_two_answers_lost() {
    let mut h = ready(|_| {});
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    exchange(&mut h, "SC 32");
    h.ctl.override_next("SC", Override::Mute);
    h.ctl.override_next("SC", Override::Mute);
    h.pump();
    h.advance(4000);
    let from = h.bodies().iter().position(|b| *b == "SC 32").unwrap();
    assert_eq!(h.bodies_from(from)[1..4], ["SC 16 V", "SC 6 V", "SC 6 V"]);
    assert_eq!(h.bodies_from(from)[4..10], RESYNC);
    assert_eq!(outcome(&h), Some(Applied));
    assert!(!h.has_event(LinkEvent::Down));
}

#[test]
fn scenario_no_answer_at_all() {
    let mut h = ready(|_| {});
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    h.ctl.mute = true;
    let from = h.sent.len();
    h.pump();
    h.advance(6000);
    assert_eq!(h.bodies_from(from)[..3], ["SC 32", "SC 16 V", "SC 6 V"]);
    assert_eq!(h.link.health(), Health::Down);
    assert_eq!(outcome(&h), Some(Unknown));
    h.advance(20_000);
    assert!(!h.bodies_from(from).contains(&"SY"));
    assert!(h.bodies_from(from)[3..].iter().all(|b| *b == "GV"));
}

/// Without a sequence id, without a current, damaged, and an `$OK` that prints nothing.
#[test]
fn scenario_refused_without_a_current() {
    for reply in [
        Override::Nk(""),
        Override::BareNak,
        Override::Ok(""),
        Override::Ok("x"),
        Override::Corrupt,
    ] {
        let mut h = ready(|_| {});
        accept(&mut h, SetCurrentPersistent(32));
        exchange(&mut h, "GS");
        exchange(&mut h, "SC 32");
        h.ctl.override_next("SC", reply.clone());
        exchange(&mut h, "SC 16 V");
        h.advance(2000);
        let from = h.bodies().iter().position(|b| *b == "SC 32").unwrap();
        assert_eq!(h.bodies_from(from)[2], "SC 6 V", "{reply:?}");
        assert_eq!(h.bodies_from(from)[3..9], RESYNC, "{reply:?}");
    }
    // One that prints the current ends the step, whatever it is.
    let mut h = ready(|_| {});
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    exchange(&mut h, "SC 32");
    h.ctl.override_next("SC", Override::Nk("12"));
    exchange(&mut h, "SC 16 V");
    exchange(&mut h, "GV");
}

/// Whatever the end of the write, and with a reboot instead of its answer.
#[test]
fn the_current_goes_back_after_every_end_of_the_write() {
    for reply in [
        Override::Nk(""),
        Override::BareNak,
        Override::Mute,
        Override::Corrupt,
    ] {
        let mut h = ready(|_| {});
        accept(&mut h, SetCurrentPersistent(32));
        exchange(&mut h, "GS");
        h.ctl.override_next("SC", reply);
        exchange(&mut h, "SC 32");
        h.advance(2000);
        let from = h.bodies().iter().position(|b| *b == "SC 32").unwrap();
        assert_eq!(h.bodies_from(from)[1..3], ["SC 16 V", "GV"]);
    }
    let mut h = ready(|_| {});
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    h.ctl.override_next("SC", Override::ReplyLost);
    exchange(&mut h, "SC 32");
    let boot = h.ctl.reboot(h.now, 0x01);
    h.inject(&boot);
    let from = h.bodies().iter().position(|b| *b == "SC 32").unwrap();
    assert_eq!(
        h.bodies_from(from)[1..3],
        ["SC 16 V", "GV"],
        "its own re-send"
    );
    assert_eq!(outcome(&h), Some(Applied));
}

#[test]
fn scenario_heartbeat_not_verified() {
    let writes_it = |change: fn(&mut FakeController), command| {
        let mut h = asleep(change);
        assert!(!h.link.snapshot().heartbeat_available);
        let from = h.sent.len();
        assert_eq!(submit(&mut h, command), Err(NotSent(StateUnknown)));
        assert!(h.bodies_from(from).is_empty());
    };
    for command in [SetCurrentPersistent(32), LEVEL_1] {
        writes_it(|c| c.heartbeat_supported = false, command);
    }
    // Lost while the command waits.
    let mut h = ready(|_| {});
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    h.link.boot.heartbeat_available = false;
    h.pump();
    assert_eq!(outcome(&h), not_sent(StateUnknown));
    assert_eq!(sent(&h, "SC 32"), 0);
    // The others do not need it.
    let mut h = ready(|c| c.heartbeat_supported = false);
    submit(&mut h, SetHardwareMax(40)).unwrap();
    h.advance(3000);
    assert_eq!(outcome(&h), Some(Applied));
}

#[test]
fn scenario_hardware_maximum() {
    let mut h = ready(|_| {});
    let bodies = frames(&mut h, SetHardwareMax(40));
    assert_eq!(bodies[..2], ["GS", "SC 40 M"]);
    assert_eq!(bodies[2..8], RESYNC);
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(h.link.snapshot().hardware_max_a(), Some(40));
    // Never twice: it cannot be changed any more.
    assert_eq!(submit(&mut h, SetHardwareMax(48)), Err(NotSent(NotOffered)));
    assert_eq!(h.link.health(), Health::Up);
}

/// "Installer maximum lowered meanwhile", "Above the installer maximum", "Level 1", "Before
/// commissioning", and the least current.
#[test]
fn scenario_bounds_of_the_maximum() {
    let range = |min_a, max_a| Err(NotSent(OutOfRange { min_a, max_a }));
    let mut h = ready(|_| {});
    assert_eq!(submit(&mut h, SetCurrentPersistent(33)), range(6, 32));
    assert_eq!(submit(&mut h, SetCurrentPersistent(6)), Ok(()));
    h.set_console_limits(limits(0, 16));
    let from = h.sent.len();
    for command in [SetCurrentPersistent(16), SetHardwareMax(40)] {
        assert_eq!(submit(&mut h, command), Err(NotSent(LimitsNotSet)));
    }
    assert!(h.bodies_from(from).is_empty());

    // Level 1: 24 A, and the hardware maximum is not shown.
    let mut h = ready(|c| c.ge_flags = 0x0020);
    assert_eq!(submit(&mut h, SetCurrentPersistent(25)), range(6, 24));
    assert_eq!(submit(&mut h, SetHardwareMax(40)), Err(NotSent(NotOffered)));
    assert_eq!(submit(&mut h, SetCurrentPersistent(24)), Ok(()));
    assert_eq!(outcome(&h), Some(Applied));

    // The hardware maximum of the controller, when it is the lowest.
    let mut h = ready(|c| c.hw_max_a = 20);
    assert_eq!(submit(&mut h, SetCurrentPersistent(21)), range(6, 20));

    // Under the installer maximum, the hardware could never be put right.
    let mut h = ready(|_| {});
    assert_eq!(submit(&mut h, SetHardwareMax(31)), range(32, 79));
    assert_eq!(submit(&mut h, SetHardwareMax(80)), range(32, 79));
    h.set_console_limits(limits(80, 16));
    assert_eq!(submit(&mut h, SetHardwareMax(79)), Err(NotSent(NotOffered)));
    // One that is not in whole amps: neither above it, nor hardware below it.
    h.set_console_limits(ConsoleLimits {
        installer_max_ma: 32_500,
        ..limits(32, 16)
    });
    assert_eq!(submit(&mut h, SetHardwareMax(32)), range(33, 79));
    assert_eq!(submit(&mut h, SetCurrentPersistent(33)), range(6, 32));
}

/// The bounds of the frame, not those of the request.
#[test]
fn scenario_installer_maximum_lowered_meanwhile() {
    let out = |min_a, max_a| not_sent(OutOfRange { min_a, max_a });
    for (command, max_a, expected) in [
        (SetCurrentPersistent(32), 20, out(6, 20)),
        (SetCurrentPersistent(32), 0, not_sent(LimitsNotSet)),
        (SetHardwareMax(40), 48, out(48, 79)),
        (SetHardwareMax(40), 80, not_sent(NotOffered)),
    ] {
        for read_first in [false, true] {
            let mut h = ready(|_| {});
            accept(&mut h, command);
            if read_first {
                exchange(&mut h, "GS");
            }
            h.set_console_limits(limits(max_a, 16));
            h.pump();
            assert_eq!(outcome(&h), expected, "{command:?} {max_a}");
            assert_eq!(sent(&h, &installer_body(command)), 0);
        }
    }
}

/// "From 24 A to 32 A": the current of the vehicle follows at the next target only.
#[test]
fn scenario_from_24_a_to_32_a() {
    let mut h = ready_as(run(24), |c| c.eeprom_max_a = 24);
    h.set_console_limits(limits(32, 32));
    h.core = Some(run(32));
    h.advance(3000);
    assert_eq!(h.ctl.capacity_a, 24, "the maximum of the controller");
    submit(&mut h, SetCurrentPersistent(32)).unwrap();
    let from = h.bodies().iter().position(|b| *b == "SC 32").unwrap();
    assert_eq!(h.bodies_from(from)[1], "SC 24 V");
    h.advance(3000);
    assert_eq!(h.ctl.capacity_a, 32);
}

/// "Another value read": the controller took another one.
#[test]
fn scenario_another_value_read() {
    let mut h = ready(|_| {});
    h.ctl.override_next("SC", Override::Nk("16"));
    submit(&mut h, SetCurrentPersistent(32)).unwrap();
    assert_eq!(outcome(&h), Some(Refused));
    // And a cable that hides it: nothing is said.
    let mut h = ready(|c| {
        c.ge_flags |= DETECTION;
        c.pp_cable_a = Some(20);
    });
    accept(&mut h, SetCurrentPersistent(32));
    exchange(&mut h, "GS");
    exchange(&mut h, "SC 32");
    h.ctl.state = 0x02;
    h.ctl.awake_state = 0x02;
    h.pump();
    assert_eq!(outcome(&h), Some(Unknown));
}

// ---- 2.3: the service level ----------------------------------------------------------------

/// Written only on 0xFE, without the vehicle flag and with the boot lock released: every state, every
/// combination of the two flags.
#[test]
fn scenario_service_level_only_while_asleep() {
    for state in 0..=0xFF {
        for vflags in [0, LOCK, VEHICLE, LOCK | VEHICLE] {
            for command in [LEVEL_1, LEVEL_2] {
                let level_2 = command == LEVEL_1;
                let mut h = asleep(|c| c.ge_flags = if level_2 { 0x21 } else { 0x20 });
                accept(&mut h, command);
                answer_state(&mut h, state, vflags);
                h.pump();
                let written = sent(&h, &installer_body(command));
                let expected = usize::from(state == 0xFE && vflags == 0);
                assert_eq!(written, expected, "{state:#04x} {vflags:#06x}");
                if state == 0xFE && vflags == VEHICLE {
                    assert_eq!(outcome(&h), not_sent(VehicleConnected));
                }
            }
        }
    }
}

/// "Default voltage": the controller goes back to it with the level.
/// "Woken by the delay timer": the timer can end the sleep, for `$SL` and for the boot lock turned
/// off, in every state in which they may go without it.
#[test]
fn scenario_woken_by_the_delay_timer() {
    let unlock = SetSafetyCheck(BootLock, false);
    for (command, state, lock) in [
        (LEVEL_1, 0xFE, 0),
        (unlock, 0xFE, LOCK),
        (unlock, 0xFE, 0),
        (unlock, 0x01, 0),
    ] {
        for (timer, expected) in [(0, 1), (TIMER, 0)] {
            let mut h = ready(|_| {});
            accept(&mut h, command);
            answer_state(&mut h, state, lock | timer);
            h.pump();
            let context = format!("{command:?} {state:#04x} {lock:#06x} {timer:#06x}");
            assert_eq!(sent(&h, &installer_body(command)), expected, "{context}");
            if timer != 0 {
                assert_eq!(outcome(&h), not_sent(StateUnknown), "{context}");
            }
        }
    }
    // The others do not depend on it.
    let mut h = ready(|c| c.ge_flags = LEVEL_2_SET | 0x2000);
    accept(&mut h, SetSafetyCheck(BootLock, true));
    answer_state(&mut h, 0x01, TIMER);
    h.pump();
    assert_eq!(sent(&h, "FF L 1"), 1);
}

#[test]
fn scenario_a_service_level_change_is_not_a_reboot() {
    for reply in [None, Some(Override::ReplyLost), Some(Override::BareNak)] {
        let mut h = asleep(|_| {});
        accept(&mut h, LEVEL_1);
        exchange(&mut h, "GS");
        if let Some(reply) = reply {
            h.ctl.override_next("SL", reply);
        }
        exchange(&mut h, "SL 1");
        h.link.request_status_now(h.now);
        let from = h.sent.len();
        // A `$GG` is due in between, which would show the default.
        h.advance(5000);
        let bodies = h.bodies_from(from);
        assert_eq!(bodies[0], "SC 16 V");
        assert_eq!(bodies[1..7], RESYNC);
        h.advance(30_000);
        assert_eq!(reboots(&h), 0);
        assert!(h.ctl.voltage_from_nova);
    }
}

#[test]
fn scenario_real_reboot_after_the_service_level() {
    for after in 0..4 {
        let mut h = asleep(|_| {});
        accept(&mut h, LEVEL_1);
        for body in ["GS", "SL 1", "SC 16 V", "GV", "GY"][..=after + 1].iter() {
            exchange(&mut h, body);
        }
        let boot = h.ctl.reboot(h.now, 0x01);
        h.inject(&boot);
        assert_eq!(reboots(&h), 1, "after {after}");
        assert!(h.has_event(LinkEvent::ControllerRebooted { lost_notice: false }));
        assert_eq!(outcome(&h), Some(Applied));
        h.advance(3000);
        assert_eq!(h.ctl.state, 0xFE, "paused again");
    }
}

/// "Right level, found by detection": it can change at the next start, so it is written.
#[test]
fn scenario_right_level_found_by_detection() {
    let mut h = asleep(|c| c.ge_flags = 0x0001);
    let bodies = frames(&mut h, LEVEL_2);
    assert_eq!(bodies[..2], ["GS", "SL 2"]);
    assert_eq!(outcome(&h), Some(Applied));
}

// ---- 2.4: checks, boot lock and display ----------------------------------------------------

/// The table of D9 in the words of the design: what each setting can be turned off in, besides A and
/// asleep with the lock released.
const WAYS_OUT: [(InstallerCommand, &[(u8, u16)]); 9] = [
    (
        OFF,
        &[
            (0x0F, 0),
            (0x0F, LOCK),
            (0x00, 0),
            (0x00, LOCK),
            (0xFE, LOCK),
        ],
    ),
    (
        SetSafetyCheck(GfiSelfTest, false),
        &[
            (0x09, 0),
            (0x09, LOCK),
            (0x00, 0),
            (0x00, LOCK),
            (0xFE, LOCK),
        ],
    ),
    (
        SetSafetyCheck(Ground, false),
        &[
            (0x07, 0),
            (0x07, LOCK),
            (0x00, 0),
            (0x00, LOCK),
            (0xFE, LOCK),
        ],
    ),
    (
        SetSafetyCheck(Temperature, false),
        &[
            (0x0A, 0),
            (0x0A, LOCK),
            (0x00, 0),
            (0x00, LOCK),
            (0xFE, LOCK),
        ],
    ),
    (
        SetSafetyCheck(SafetyCheck::StuckRelay, false),
        &[(0x08, 0), (0x08, LOCK)],
    ),
    (SetSafetyCheck(BootLock, false), &[(0xFE, LOCK)]),
    (SetSafetyCheck(Diode, false), &[]),
    (SetSafetyCheck(Vent, false), &[]),
    (SetSafetyCheck(OverCurrent, false), &[]),
];

/// Every state, the vehicle flag and the boot lock clear and set, off and on, for each setting.
#[test]
fn scenario_the_way_out_of_the_fault_of_each_setting() {
    for (off, ways) in WAYS_OUT {
        let on = match off {
            SetSafetyCheck(check, _) => SetSafetyCheck(check, true),
            _ => ON,
        };
        let bit = match off {
            SetSafetyCheck(check, _) => CHECKS.iter().find(|(c, _)| *c == check).unwrap().1,
            _ => 0,
        };
        for command in [off, on] {
            let flags = match command {
                OFF => DETECTION,
                c if c == on => bit,
                _ => 0,
            };
            for state in 0..=0xFF {
                for vflags in [0, LOCK, VEHICLE, LOCK | VEHICLE] {
                    let mut h = ready(|c| c.ge_flags = LEVEL_2_SET | flags);
                    accept(&mut h, command);
                    answer_state(&mut h, state, vflags);
                    h.pump();
                    let written = sent(&h, &installer_body(command)) == 1;
                    let quiet = vflags == 0 && matches!(state, 0x01 | 0xFE);
                    let way_out = command == off && ways.contains(&(state, vflags));
                    assert_eq!(
                        written,
                        quiet || way_out,
                        "{command:?} in {state:#04x} {vflags:#06x}"
                    );
                    let body = installer_body(command);
                    assert_eq!(written, installer_may_write(&body, state, vflags));
                }
            }
        }
    }
}

/// The controller runs `command`, sent by someone else than Nova: its `$AT`, if any, is delivered.
fn run_by_another(h: &mut Harness, command: ConsoleCommand) {
    let frame = command.encode(SeqId::FIRST).unwrap();
    let answer = h.ctl.on_frame(h.now, frame.as_bytes());
    for l in answer.split_inclusive(|&b| b == b'\r') {
        if l.starts_with(b"$AT") {
            h.receive(l);
        }
    }
}

/// D9: 0xFE is written over the fault by `$FS`, and 0x00 by `$FE`.
#[test]
fn scenario_the_way_out_stays_open_after_fs_then_fe() {
    for (check, fault) in [
        (GfiSelfTest, 0x09),
        (Ground, 0x07),
        (Temperature, 0x0A),
        (SafetyCheck::StuckRelay, 0x08),
    ] {
        let (fs, fe) = (ConsoleCommand::Sleep, ConsoleCommand::Enable);
        for (commands, state) in [
            (Vec::new(), fault),
            (Vec::from([fs.clone()]), 0xFE),
            (Vec::from([fs, fe]), 0x00),
        ] {
            let open = commands.is_empty();
            let mut ctl = FakeController::idle_v9();
            ctl.at_events = true;
            ctl.boot_locked = true;
            ctl.state = fault;
            // A target that sends neither `$FS` nor `$FE` itself.
            let (current_a, start) = (16, Start::Hold);
            let mut h = Harness::started(ctl, Some(TargetKind::Run { current_a, start }));
            h.advance(3500);
            for command in commands {
                run_by_another(&mut h, command);
            }
            assert_eq!(h.ctl.state, state);
            submit(&mut h, SetSafetyCheck(check, false)).unwrap();
            let expected = if open || check != SafetyCheck::StuckRelay {
                Some(Applied)
            } else {
                not_sent(StateUnknown)
            };
            assert_eq!(outcome(&h), expected, "{check:?} in {state:#04x}");
            assert_eq!(h.ctl.state, state, "judged in it");
        }
    }
}

/// "Stuck relay seen, then hidden by a pause": outside 0x08, its check is not turned off while a
/// stuck relay was seen or the controller has the flag of a hard fault.
#[test]
fn scenario_stuck_relay_seen_then_hidden_by_a_pause() {
    let off = SetSafetyCheck(SafetyCheck::StuckRelay, false);
    let ends = |seen: bool, state: u8, vflags: u16, command| {
        let mut h = ready(|_| {});
        if seen {
            let at = h.ctl.enter_fault(h.now, 0x08);
            h.receive(&at);
        }
        accept(&mut h, command);
        answer_state(&mut h, state, vflags);
        h.pump();
        h.advance(10_000);
        outcome(&h)
    };
    assert_eq!(ends(false, 0xFE, 0, off), Some(Applied));
    assert_eq!(ends(true, 0xFE, 0, off), not_sent(StateUnknown));
    for state in [0x01, 0xFE] {
        assert_eq!(ends(false, state, FAULT, off), not_sent(StateUnknown));
    }
    // In its own state it goes, and a state of the main loop ends the doubt.
    for vflags in [0, FAULT, LOCK | FAULT] {
        assert_eq!(ends(true, 0x08, vflags, off), Some(Applied));
    }
    assert_eq!(ends(true, 0x01, 0, off), Some(Applied));
    // No other check hides the relay.
    let ground = SetSafetyCheck(Ground, false);
    assert_eq!(ends(true, 0xFE, FAULT, ground), Some(Applied));
}

#[test]
fn scenario_boot_lock_turned_on() {
    let mut h = ready(|c| {
        c.boot_lock_enabled = false;
        c.ge_flags = LEVEL_2_SET | 0x2000;
    });
    let releases = sent(&h, "SB");
    submit(&mut h, SetSafetyCheck(BootLock, true)).unwrap();
    assert_eq!(outcome(&h), Some(Applied));
    h.advance(60_000);
    assert_eq!(reboots(&h), 0);
    assert_eq!(sent(&h, "SB"), releases);

    // "Next start": once, after the current and the voltage.
    let boot = h.ctl.boot(h.now, false);
    assert!(h.ctl.boot_locked);
    let from = h.sent.len();
    h.inject(&boot);
    h.advance(10_000);
    let bodies = h.bodies_from(from);
    let release = bodies.iter().position(|b| *b == "SB").expect("a release");
    let first = |name: &str| bodies.iter().position(|b| b.starts_with(name)).unwrap();
    assert!(first("SC ") < release && first("SV ") < release);
    assert_eq!(bodies.iter().filter(|b| **b == "SB").count(), 1);
    assert_eq!(reboots(&h), 1);
    assert_eq!(h.ctl.state, 0x01);
}

#[test]
fn scenario_boot_lock_turned_off_while_asleep() {
    let locked = || {
        let mut ctl = FakeController::idle_v9();
        ctl.boot_locked = true;
        let mut h = Harness::started(ctl, PAUSED);
        h.advance(3500);
        assert_eq!((h.ctl.state, h.ctl.boot_locked), (0xFE, true));
        h
    };
    let mut h = locked();
    submit(&mut h, SetSafetyCheck(BootLock, false)).unwrap();
    assert_eq!(outcome(&h), Some(Applied));
    h.advance(60_000);
    assert_eq!(reboots(&h), 0);
    for body in ["SB", "FE"] {
        assert_eq!(sent(&h, body), 0);
    }
    // The controller shows its lock until `$SB` or a restart.
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0xFE, true));
    assert!(!h.ctl.boot_lock_enabled);

    // "Waiting awake".
    let mut h = locked();
    accept(&mut h, SetSafetyCheck(BootLock, false));
    h.ctl.state = 0x00;
    h.pump();
    assert_eq!(outcome(&h), not_sent(StateUnknown));
    assert_eq!(sent(&h, "FF L 0"), 0);
}

// ---- 2.5: calibration and counters ---------------------------------------------------------

#[test]
fn scenario_calibration_is_read_outside_the_resync() {
    let mut h = ready(|_| {});
    let c = h.link.snapshot().calibration.expect("read").value;
    assert_eq!((c.scale, c.offset_ma), (220, 0));
    let synced = h.sent.iter().position(|s| s.body == "GS").unwrap();
    assert!(!h.bodies()[..=synced].contains(&"GA"));
    assert_eq!(sent(&h, "GA"), 1);
    h.advance(295_000);
    assert_eq!(sent(&h, "GA"), 1);
    h.advance(6_000);
    assert_eq!(sent(&h, "GA"), 2);
}

/// "Refused" and "Never answered": the other frames, and their order, are those of a controller that
/// answers.
#[test]
fn scenario_calibration_refused_or_never_answered() {
    let control = |h: &Harness| -> Vec<String> {
        let bodies = h.bodies().into_iter();
        let control = bodies.filter(|b| !b.starts_with('G') || matches!(*b, "GV" | "GY"));
        control.map(String::from).collect()
    };
    let mut answered = ready(|_| {});
    answered.advance(700_000);
    let mut refused = ready(|c| c.absent = Vec::from(["GA"]));
    refused.advance(700_000);
    let mut lost = ready(|c| {
        for _ in 0..8 {
            c.override_next("GA", Override::Mute);
        }
    });
    lost.advance(700_000);
    for h in [&refused, &lost] {
        assert!(!h.has_event(LinkEvent::Down));
        assert_eq!(h.link.health(), Health::Up);
        assert_eq!(sent(h, "GA"), 3, "once per period");
        assert_eq!(h.link.snapshot().calibration, None);
        assert_eq!(h.ctl.capacity_a, 16);
        assert_eq!(control(h), control(&answered));
        let synced = |h: &Harness| -> Vec<u64> {
            let syncs = h.events.iter();
            let syncs = syncs.filter(|e| matches!(e.event, LinkEvent::Synced { .. }));
            syncs.map(|e| e.at_ms).collect()
        };
        assert_eq!(synced(&answered).len(), 1);
        assert_eq!(synced(h), synced(&answered));
    }
}

/// The first reading after the write decides, also when the one before the write shows the value.
#[test]
fn scenario_calibration_written() {
    for (scale, offset_ma) in [(-32_768, 32_767), (32_767, -32_768), (221, -135)] {
        let mut h = ready(|_| {});
        let bodies = frames(&mut h, calibration(scale, offset_ma));
        assert_eq!(bodies[0], "GS");
        assert_eq!(bodies[1], format!("SA {scale} {offset_ma}"));
        assert_eq!(bodies[2..8], RESYNC);
        assert_eq!(outcome(&h), Some(Applied));
        assert_eq!(sent(&h, "GA"), 2, "one reading more");
    }
}

/// The controller of `m1` reads -135 as another number (F20).
#[test]
fn a_negative_offset_read_back_wrong_is_not_done() {
    let mut h = ready(|_| {});
    accept(&mut h, calibration(220, -135));
    exchange(&mut h, "GS");
    exchange(&mut h, "SA 220 -135");
    h.ctl.calibration = [220, -2865];
    h.pump();
    assert_eq!(outcome(&h), Some(Refused));
    let c = h.link.snapshot().calibration.unwrap().value;
    assert_eq!(c.offset_ma, -2865, "what is in force is shown");
}

/// The value is written, then changed before it is read: the reading before the write, or none at
/// all, would say otherwise.
#[test]
fn the_outcome_is_that_of_a_reading_after_the_write() {
    // Never applied, although the last reading before it showed the old value.
    let mut h = ready(|_| {});
    h.ctl.override_next("SA", Override::Ok(""));
    submit(&mut h, calibration(100, 1)).unwrap();
    assert_eq!(outcome(&h), Some(Refused));
    // The slot stays taken once synced, until that reading.
    let mut h = ready(|_| {});
    accept(&mut h, calibration(100, 1));
    for body in ["GS", "SA 100 1", "GV", "GY", "SV 229999", "GE", "GC", "GS"] {
        exchange(&mut h, body);
        assert_eq!(outcome(&h), None, "after {body}");
    }
    h.drain_events();
    assert_eq!(h.link.health(), Health::Up);
    let grant = test_grant(h.now + 10_000);
    let second = h.link.submit_installer(h.now, ON, grant, h.now + 3000);
    assert_eq!(second, Err(NotSent(Busy)));
    h.pump();
    assert_eq!(outcome(&h), Some(Applied));
}

/// That reading is lost, refused or not readable: unknown at once. The link stays up.
#[test]
fn the_reading_after_the_write_fails() {
    for (command, name) in [(calibration(100, 1), "GA"), (ResetFaultCounters, "GF")] {
        for reply in [
            Override::Mute,
            Override::BareNak,
            Override::Nk(""),
            Override::Ok("what"),
        ] {
            let mut h = ready(|c| c.fault_counts = [1, 2, 3]);
            h.ctl.override_next(name, reply.clone());
            submit(&mut h, command).unwrap();
            h.advance(2500);
            assert_eq!(outcome(&h), Some(Unknown), "{command:?} {reply:?}");
            assert_eq!(sent(&h, &installer_body(command)), 1);
            h.advance(10_000);
            assert_eq!(h.link.health(), Health::Up);
            assert!(!h.has_event(LinkEvent::Down));
        }
        // The link goes before it.
        let mut h = ready(|c| c.fault_counts = [1, 2, 3]);
        accept(&mut h, command);
        exchange(&mut h, "GS");
        assert!(h.step());
        for _ in RESYNC {
            assert!(h.step());
        }
        h.ctl.mute = true;
        h.advance(20_000);
        assert_eq!(outcome(&h), Some(Unknown));
    }
}

#[test]
fn scenario_counters_reset() {
    let mut h = ready(|c| c.fault_counts = [1, 0, 3]);
    let bodies = frames(&mut h, ResetFaultCounters);
    assert_eq!(bodies[..2], ["GS", "FC"]);
    assert_eq!(bodies[2..8], RESYNC);
    assert_eq!(outcome(&h), Some(Applied));
    let c = h.link.snapshot().fault_counters.unwrap().value;
    assert_eq!(
        (c.gfi_trips, c.no_ground_trips, c.stuck_relay_trips),
        (0, 0, 0)
    );

    // Its answer lost, and done all the same: not sent again.
    let mut h = ready(|c| c.fault_counts = [1, 0, 3]);
    h.ctl.override_next("FC", Override::ReplyLost);
    submit(&mut h, ResetFaultCounters).unwrap();
    h.advance(30_000);
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(sent(&h, "FC"), 1);

    // Counted again since: not done.
    let mut h = ready(|c| c.fault_counts = [1, 0, 3]);
    h.ctl.override_next("FC", Override::Ok(""));
    submit(&mut h, ResetFaultCounters).unwrap();
    assert_eq!(outcome(&h), Some(Refused));
}

// ---- 2.6: "already set" on a new reading ---------------------------------------------------

/// A command, the read of its value, and what somebody does at the menu of the controller.
type Case = (InstallerCommand, &'static str, fn(&mut FakeController));

/// The asked value is in force at the sync; `menu` changes it.
const SET_AT_THE_SYNC: [Case; 8] = [
    (OFF, "GE", |c| c.ge_flags |= DETECTION),
    (SetSafetyCheck(Ground, true), "GE", |c| c.ge_flags |= 0x0008),
    (SetSafetyCheck(BootLock, true), "GE", |c| {
        c.ge_flags |= 0x2000
    }),
    (LEVEL_2, "GE", |c| c.ge_flags = 0x0020),
    (SetDisplayType(DisplayType::Colour), "GE", |c| {
        c.ge_flags |= 0x0100
    }),
    (SetCurrentPersistent(16), "GC", |c| c.eeprom_max_a = 20),
    (calibration(220, 0), "GA", |c| c.calibration = [220, 1]),
    (ResetFaultCounters, "GF", |c| c.fault_counts = [0, 1, 0]),
];

#[test]
fn scenario_already_set_on_a_new_reading() {
    for (command, read, menu) in SET_AT_THE_SYNC {
        // Still so: one reading, nothing written.
        let mut h = asleep(|_| {});
        assert_eq!(frames(&mut h, command), [read], "{command:?}");
        assert_eq!(outcome(&h), Some(AlreadySet), "{command:?}");

        // Changed at the menu since the sync: written.
        let mut h = asleep(|_| {});
        menu(&mut h.ctl);
        let bodies = frames(&mut h, command);
        let body = installer_body(command);
        assert_eq!(bodies[..3], [read, "GS", &body], "{command:?}");
        assert_eq!(outcome(&h), Some(Applied), "{command:?}");
    }
}

/// The last reading shows another value: no exchange more. What the menu made of it meanwhile does
/// not matter (I3 is about a value found set).
#[test]
fn another_value_costs_no_exchange_more() {
    for (command, _, menu) in SET_AT_THE_SYNC {
        let mut h = asleep(menu);
        let bodies = frames(&mut h, command);
        let body = installer_body(command);
        assert_eq!(bodies[..2], ["GS", &body], "{command:?}");
        assert_eq!(outcome(&h), Some(Applied), "{command:?}");
    }
}

/// The reading is lost, refused or damaged: the command ends within its 3 s, nothing written.
#[test]
fn the_reading_of_the_value_fails() {
    for (command, read, menu) in SET_AT_THE_SYNC {
        for reply in [
            Override::Mute,
            Override::BareNak,
            Override::Nk(""),
            Override::Corrupt,
            Override::Ok("what"),
        ] {
            let mut h = asleep(|_| {});
            menu(&mut h.ctl);
            h.ctl.override_next(read, reply.clone());
            submit(&mut h, command).unwrap();
            h.advance(2_999);
            let context = format!("{command:?} {reply:?}");
            assert_eq!(outcome(&h), not_sent(StateUnknown), "{context}");
            h.advance(10_000);
            assert_eq!(sent(&h, &installer_body(command)), 0, "{context}");
            assert_eq!(h.link.health(), Health::Up);
        }
    }
}

/// The poll of the same value, sent before the request: its answer is older than the request.
#[test]
fn a_poll_in_flight_does_not_say_already_set() {
    let mut h = asleep(|c| c.fault_counts = [0; 3]);
    h.ctl.override_next("GF", Override::Mute);
    h.advance_until(310_000, |h| h.sent.last().is_some_and(|s| s.body == "GF"));
    let seq = h.sent.last().unwrap().seq;
    accept(&mut h, ResetFaultCounters);
    h.receive(&line(&format!("OK 0 0 0 :{seq:02X}")));
    assert_eq!(h.link.take_installer_outcome(), None);
    h.ctl.fault_counts = [1, 0, 0];
    h.pump();
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(sent(&h, "FC"), 1);
}

/// The reading of a command that was given up is not that of the next one.
#[test]
fn a_reading_for_an_earlier_command_does_not_say_already_set() {
    let mut h = asleep(|_| {});
    let grant = test_grant(h.now + 500);
    assert_eq!(h.installer_only(OFF, grant), Ok(()));
    let _late = h.send_one().expect("a GE");
    let read = h.sent.last().unwrap().clone();
    assert_eq!(read.body, "GE");
    h.now += 500;
    h.link.handle_tick(h.now);
    h.drain_events();
    assert_eq!(outcome(&h), not_sent(GrantExpired));

    h.ctl.ge_flags |= DETECTION;
    accept(&mut h, OFF);
    h.receive(&line(&format!("OK 16 0021 :{:02X}", read.seq)));
    assert_eq!(h.link.take_installer_outcome(), None);
    h.pump();
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(writes(&h), 1);
}

// ---- 2.7: the restart of the controller ----------------------------------------------------

/// Synced with this stuck relay check, in `state` with `vflags` for the `$GS` of a restart. `heard`:
/// an `$AB` of this run of Nova.
fn restart_in(state: u8, vflags: u16, checked: bool, heard: bool) -> InstallerOutcome {
    let mut h = ready(|c| c.ge_flags = LEVEL_2_SET | if checked { 0 } else { RELAY_CHECK_OFF });
    h.link.installer.boot_heard_for_test(heard);
    h.expect_boot_heard(heard);
    accept(&mut h, RestartController);
    exchange(&mut h, "GE");
    answer_state(&mut h, state, vflags);
    h.pump();
    let context = format!("{state:#04x} {vflags:#06x} {checked} {heard}");
    let expected = may_restart(state, vflags, checked, false, heard);
    assert_eq!(sent(&h, "FR"), usize::from(expected), "{context}");
    h.advance(20_000);
    assert!(h.link.installer.pending_none(), "{context}");
    outcome(&h).expect("an outcome")
}

/// Every state, every combination of the flags that count, the check on and off, with and without an
/// `$AB` of this run: against the independent copy of the table, then line by line.
#[test]
fn scenario_restart_table() {
    let bits = [FAULT, RELAY_ON, TRIPPED, VEHICLE];
    for state in 0..=0xFF {
        // Other than the ones of the table, a few are enough.
        if (0x12..0xF8).contains(&state) && state % 32 != 0 {
            continue;
        }
        for set in 0..16u16 {
            let set_bits = bits.iter().enumerate();
            let vflags = set_bits.filter(|(i, _)| set >> i & 1 == 1).map(|(_, b)| b);
            let vflags = vflags.sum();
            for (checked, heard) in [(true, true), (true, false), (false, true), (false, false)] {
                restart_in(state, vflags, checked, heard);
            }
        }
    }
}

#[test]
fn scenario_restart_line_by_line() {
    let refused = |reason| NotSent(reason);
    // The frame is written, and no start is seen.
    let sent = Unknown;
    for heard in [false, true] {
        for checked in [false, true] {
            let ends = |state, vflags| restart_in(state, vflags, checked, heard);
            // Relay on: whatever the state.
            for state in [0x00, 0x01, 0x02, 0x03, 0x06, 0xFE, 0xFF] {
                assert_eq!(ends(state, RELAY_ON), refused(ChargeInProgress));
            }
            assert_eq!(ends(0x03, 0), refused(ChargeInProgress));
            assert_eq!(ends(0x04, 0), refused(VehicleConnected));
            for fault in (0x05..=0x0B).chain([0x0E, 0x0F, 0x10, 0x11]) {
                assert_eq!(ends(fault, VEHICLE), refused(VehicleConnected));
                if fault != 0x08 {
                    assert_eq!(ends(fault, 0), sent, "{fault:#04x}");
                }
            }
            for state in [0x01, 0x02, 0xFE] {
                for flag in [FAULT, TRIPPED] {
                    assert_eq!(ends(state, VEHICLE | flag), refused(VehicleConnected));
                }
            }
            for vflags in [0, VEHICLE] {
                assert_eq!(ends(0x01, vflags), sent);
                assert_eq!(ends(0x02, vflags), sent);
            }
            let relay = if checked { sent } else { refused(StuckRelay) };
            assert_eq!(ends(0x08, 0), relay);
            for state in [0x00, 0xFE, 0xFF] {
                let open = checked || heard;
                let expected = if open { sent } else { refused(StuckRelay) };
                for vflags in [0, VEHICLE] {
                    assert_eq!(ends(state, vflags), expected, "{state:#04x}");
                }
                assert_eq!(ends(state, FAULT), relay, "found stuck while running");
            }
            // Reserved by the controller, or not known at all.
            for state in [0x0C, 0x0D, 0x12, 0x42, 0xFD] {
                assert_eq!(ends(state, 0), refused(StateUnknown), "{state:#04x}");
            }
        }
    }
}

/// "State overwritten": seen by `$AB`, `$GS` or `$AT`, then hidden; ended by a state of the main loop
/// or a start with another result, not by a cut of the link or a reboot that was only inferred.
#[test]
fn scenario_restart_after_a_stuck_relay_was_seen() {
    let seen = |by: u8| {
        let mut h = asleep(|c| c.ge_flags = LEVEL_2_SET | RELAY_CHECK_OFF);
        let boot = h.ctl.reboot(h.now, 0x01);
        h.inject(&boot);
        h.advance(3000);
        match by {
            0 => {
                let boot = h.ctl.reboot_with_postcode(h.now, 0x08, 0x08);
                h.inject(&boot);
            }
            1 => {
                h.ctl.state = 0x08;
                h.link.request_status_now(h.now);
                h.pump();
            }
            _ => {
                let at = h.ctl.enter_fault(h.now, 0x08);
                h.inject(&at);
            }
        }
        h.advance(3000);
        assert_eq!(h.link.health(), Health::Up);
        h.ctl.boot_locked = false;
        h.ctl.state = 0xFE;
        h
    };
    let ends = |h: &mut Harness| {
        submit(h, RestartController).unwrap();
        h.advance(20_000);
        outcome(h)
    };
    for by in 0..3 {
        let mut h = seen(by);
        assert_eq!(ends(&mut h), not_sent(StuckRelay), "seen {by}");
        // A cut does not end it.
        h.ctl.mute = true;
        h.advance(20_000);
        h.ctl.mute = false;
        h.advance(10_000);
        assert_eq!(h.link.health(), Health::Up);
        assert_eq!(ends(&mut h), not_sent(StuckRelay), "seen {by}, after a cut");
        // Nor a start that was not heard.
        let _lost = h.ctl.reboot(h.now, 0xFE);
        h.link.request_status_now(h.now);
        h.advance(5000);
        assert!(h.has_event(LinkEvent::ControllerRebooted { lost_notice: true }));
        h.ctl.state = 0xFE;
        assert_eq!(ends(&mut h), not_sent(StuckRelay), "seen {by}, inferred");
        // A state of its main loop does.
        h.ctl.state = 0x01;
        h.ctl.boot_locked = false;
        let at = h.ctl.at_line();
        h.inject(&at);
        h.ctl.state = 0xFE;
        assert_eq!(ends(&mut h), Some(Unknown), "seen {by}, then ready: sent");

        // So does a start with another result.
        let mut h = seen(by);
        let boot = h.ctl.reboot(h.now, 0xFE);
        h.inject(&boot);
        h.advance(3000);
        h.ctl.state = 0xFE;
        assert_eq!(
            ends(&mut h),
            Some(Unknown),
            "seen {by}, then restarted: sent"
        );
    }
    // With the check on, it is what tests the relay again.
    let mut h = asleep(|_| {});
    let at = h.ctl.enter_fault(h.now, 0x08);
    h.inject(&at);
    h.ctl.state = 0xFE;
    assert_eq!(ends(&mut h), Some(Unknown));
    // Not with a vehicle.
    let mut h = asleep(|_| {});
    let at = h.ctl.enter_fault(h.now, 0x08);
    h.inject(&at);
    h.ctl.state = 0xFE;
    h.ctl.extra_vflags = VEHICLE;
    assert_eq!(ends(&mut h), not_sent(VehicleConnected));
}

/// "Check turned off on the controller's menu" (I2), and turned on: the `$GE` of the restart decides.
#[test]
fn scenario_restart_reads_the_setting_again() {
    for (at_the_sync, menu, expected) in [
        (0, RELAY_CHECK_OFF, not_sent(StuckRelay)),
        (RELAY_CHECK_OFF, 0, Some(Unknown)),
    ] {
        let mut h = ready(|c| c.ge_flags = LEVEL_2_SET | at_the_sync);
        h.ctl.state = 0x08;
        h.ctl.ge_flags = LEVEL_2_SET | menu;
        let bodies = frames(&mut h, RestartController);
        assert_eq!(bodies[..2], ["GE", "GS"]);
        assert_eq!(bodies.get(2).is_some_and(|b| b == "FR"), menu == 0);
        h.advance(20_000);
        assert_eq!(outcome(&h), expected);
    }
}

/// "Heartbeat unavailable", and without a fresh target.
#[test]
fn scenario_restart_without_heartbeat_or_target() {
    let mut h = ready(|c| c.heartbeat_supported = false);
    assert_eq!(frames(&mut h, RestartController)[..3], ["GE", "GS", "FR"]);
    let mut h = ready(|_| {});
    h.core = None;
    h.advance(15_000);
    assert_eq!(frames(&mut h, RestartController)[..3], ["GE", "GS", "FR"]);
}

#[test]
fn scenario_restart_done_by_its_start() {
    // The start is good, or fails; heard, or only inferred.
    for (postcode, notified) in [(0x00, true), (0x09, true), (0x00, false)] {
        let mut h = ready(|_| {});
        submit(&mut h, RestartController).unwrap();
        assert!(h.link.controller_restarting());
        assert_eq!(h.ctl.restarts_requested, [h.now]);
        h.advance(1500);
        let boot = h.ctl.reboot_with_postcode(h.now, 0x01, postcode);
        if notified {
            h.inject(&boot);
        } else {
            h.advance(3000);
        }
        assert_eq!(outcome(&h), Some(Applied), "{postcode:#04x} {notified}");
        assert!(!h.link.controller_restarting());
        assert_eq!(reboots(&h), 1);
        h.advance(60_000);
        assert_eq!(sent(&h, "FR"), 1);
        assert_eq!(h.link.health(), Health::Up);
    }
}

/// "Restart without a reply": the frames after it are those of a link in service.
#[test]
fn scenario_restart_without_a_reply() {
    let mut h = ready(|_| {});
    submit(&mut h, RestartController).unwrap();
    let from = h.sent.len();
    h.advance(12_000);
    assert_eq!(h.link.health(), Health::Up);
    let bodies = h.bodies_from(from);
    assert!(!bodies.contains(&"GV"), "{bodies:?}");
    assert!(bodies.contains(&"SY") && bodies.contains(&"GS"));
    assert!(!h.has_event(LinkEvent::InstallerResync));
    assert_eq!(reboots(&h), 0);
    assert_eq!(outcome(&h), None);
    // "Frame lost".
    h.advance(8_000);
    assert_eq!(outcome(&h), Some(Unknown));
    assert_eq!(sent(&h, "FR"), 1);
    h.advance(60_000);
    assert_eq!(sent(&h, "FR"), 1);
}

/// Three other frames without an answer take the link down, as without the restart.
#[test]
fn a_restart_is_not_a_failed_attempt() {
    let mut h = ready(|_| {});
    submit(&mut h, RestartController).unwrap();
    let from = h.sent.len();
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.link.health() == Health::Down);
    assert_eq!(h.sent.len() - from, 3, "{:?}", h.bodies_from(from));
}

/// "Slow start": the link goes down meanwhile. At 20 s exactly, and later.
#[test]
fn scenario_slow_start() {
    for (start_ms, expected) in [(14_000, Applied), (19_999, Applied), (20_001, Unknown)] {
        let mut h = ready(|_| {});
        submit(&mut h, RestartController).unwrap();
        h.ctl.mute = true;
        h.advance(12_000);
        assert_eq!(h.link.health(), Health::Down);
        assert_eq!(outcome(&h), None);
        assert!(h.link.controller_restarting());
        h.advance(start_ms - 12_000);
        h.ctl.mute = false;
        let boot = h.ctl.boot(h.now, false);
        h.inject(&boot);
        assert_eq!(outcome(&h), Some(expected), "{start_ms}");
        h.advance(5000);
        assert_eq!(h.link.health(), Health::Up);
        assert_eq!(h.installer_outcomes.len(), 1);
        assert_eq!(sent(&h, "FR"), 1);
    }
}

/// The next turn of the link comes after the end of the wait, with the `$AB` in it: too late.
#[test]
fn a_start_read_after_the_end_of_the_wait_is_not_in_time() {
    for (start_ms, expected) in [(20_000, Applied), (20_001, Unknown)] {
        let mut h = ready(|_| {});
        submit(&mut h, RestartController).unwrap();
        h.now += start_ms;
        let boot = h.ctl.boot(h.now, false);
        h.inject(&boot);
        assert_eq!(outcome(&h), Some(expected), "{start_ms}");
        assert_eq!(reboots(&h), 1, "handled all the same");
    }
}

/// A pause asked while the controller starts, which runs what it received after its POST: a fault
/// of the start stays shown. With and without its report, and its `$AB`.
#[test]
fn a_pause_asked_during_the_start_does_not_hide_its_fault() {
    for postcode in [0x07, 0x08, 0x09] {
        for case in 0..8 {
            let (lock, report, heard) = (case & 1 != 0, case & 2 != 0, case & 4 != 0);
            let context = format!("{postcode:#04x} lock {lock} report {report} heard {heard}");
            let mut h = ready(|c| c.boot_lock_enabled = lock);
            submit(&mut h, RestartController).unwrap();
            h.advance(1000);
            h.ctl.power_on(h.now);
            let at = h.ctl.boot_report();
            if report {
                h.inject(&at);
            }
            h.advance(1500);
            let from = h.sent.len();
            h.core = PAUSED;
            h.set_target(TargetKind::Pause);
            // F32: the start takes 4.93 s.
            h.advance(2430);
            assert!(!h.ctl.buffered().iter().any(|b| b == "FS"), "{context}");
            assert!(!h.ctl.buffered().is_empty());
            let boot = h.ctl.fail_boot(h.now, postcode);
            h.inject(&if heard {
                boot
            } else {
                without_boot_notice(&boot)
            });
            h.advance(30_000);
            assert_eq!(h.ctl.state, postcode, "{context}");
            assert_eq!(h.link.observed_state(), Some(postcode), "{context}");
            assert!(!h.bodies_from(from).contains(&"FS"), "{context}");
        }
    }
}

/// "Console during a start that fails": the console's `$GS` gets no answer, and the start reports
/// state 0x00 before its fault. The command ends by itself, in its own time.
#[test]
fn scenario_console_during_a_start_that_fails() {
    for (text, lock, meter_ms) in [
        ("$FS", false, 10_000),
        ("$FS", true, 10_000),
        ("$FD", false, 10_000),
        ("$FD", true, 10_000),
        ("$FS", false, 1000),
        ("$FD", true, 1000),
    ] {
        let context = format!("{text} lock {lock} meter {meter_ms}");
        // At its usual period, a `$GG` without an answer goes again before anything of the console.
        let mut config = LinkConfig::default();
        config.polls.meter_ms = meter_ms;
        let mut h = ready_with(config, RUN_16, |c| c.boot_lock_enabled = lock);
        submit(&mut h, RestartController).unwrap();
        h.advance(1000);
        h.ctl.power_on(h.now);
        h.advance(500);
        let id = h.console(text).unwrap();
        // F32: `$AT` 0x00 at 3.37 s, `$AB` at 4.93 s.
        h.advance(1870);
        let first = if meter_ms == 1000 { "GG" } else { "GS" };
        assert_eq!(h.ctl.buffered(), [first], "{context}");
        let report = h.ctl.boot_report();
        h.inject(&report);
        h.advance(1130);
        let result = h.console_outcome(id).map(|o| &o.result);
        assert_eq!(result, Some(&ConsoleResult::Expired), "{context}");
        h.advance(430);
        let boot = h.ctl.fail_boot(h.now, 0x08);
        h.inject(&boot);
        h.advance(30_000);
        assert!(h.console_bodies().is_empty(), "{context}");
        assert_eq!(h.ctl.state, 0x08, "{context}");
    }
}

/// The frame of the restart was lost: the console's command goes after its `$GS`.
#[test]
fn a_console_command_after_a_lost_restart_goes_after_a_new_reading() {
    let mut h = ready(|_| {});
    submit(&mut h, RestartController).unwrap();
    h.advance(1500);
    let id = h.console("$FS").unwrap();
    h.advance(1000);
    assert_eq!(h.console_bodies(), ["FS"]);
    let result = &h.console_outcome(id).unwrap().result;
    assert!(matches!(result, ConsoleResult::Ok(_)), "{result:?}");
}

/// The frame of the restart was lost: a pause asked meanwhile goes after one `$GS`.
#[test]
fn a_pause_asked_after_a_lost_restart_goes_after_a_new_reading() {
    let mut h = ready(|_| {});
    submit(&mut h, RestartController).unwrap();
    h.advance(1000);
    let from = h.sent.len();
    h.core = PAUSED;
    h.set_target(TargetKind::Pause);
    h.advance(1000);
    assert_eq!(h.bodies_from(from)[..2], ["GS", "FS"]);
    assert_eq!((h.ctl.state, outcome(&h)), (0xFE, None));
}

#[test]
fn the_wait_of_a_restart_is_a_deadline_of_the_link() {
    let mut h = ready(|_| {});
    submit(&mut h, RestartController).unwrap();
    let end = h.now + 20_000;
    assert!(h.link.next_deadline_ms().is_some_and(|d| d <= end));
    h.link.handle_tick(end - 1);
    assert_eq!(h.link.take_installer_outcome(), None);
    h.link.handle_tick(end);
    assert_eq!(h.link.take_installer_outcome(), Some(Unknown));
}

#[test]
fn scenario_second_restart_too_soon() {
    let mut h = ready(|_| {});
    submit(&mut h, RestartController).unwrap();
    h.advance(1000);
    // During the wait, and during the time after it.
    assert_eq!(submit(&mut h, RestartController), Err(NotSent(Busy)));
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance(19_000);
    let from = h.sent.len();
    let too_soon = |retry_after_s| Err(NotSent(TooSoon { retry_after_s }));
    assert_eq!(submit(&mut h, RestartController), too_soon(40));
    assert!(h.bodies_from(from).is_empty());
    h.advance(39_999);
    assert_eq!(submit(&mut h, RestartController), too_soon(1));
    h.advance(1);
    submit(&mut h, RestartController).unwrap();
    assert_eq!(sent(&h, "FR"), 2);
}

/// One that was refused or lost its reading is no restart.
#[test]
fn a_restart_never_sent_does_not_start_the_spacing() {
    let mut h = ready(|_| {});
    h.ctl.override_next("GE", Override::Mute);
    submit(&mut h, RestartController).unwrap();
    h.advance(2500);
    assert_eq!(outcome(&h), not_sent(StateUnknown));
    submit(&mut h, RestartController).unwrap();
    assert_eq!(sent(&h, "FR"), 1);
}

#[test]
fn scenario_update_started_meanwhile() {
    let update = |h: &mut Harness| {
        let update_hold = true;
        h.set_console_limits(ConsoleLimits {
            update_hold,
            ..h.console_limits
        });
    };
    let reset = |h: &mut Harness| {
        let reset_latch = true;
        h.set_console_limits(ConsoleLimits {
            reset_latch,
            ..h.console_limits
        });
    };
    for hold in [update as fn(&mut Harness), reset] {
        for read in 0..3 {
            let mut h = ready(|_| {});
            accept(&mut h, RestartController);
            for body in &["GE", "GS"][..read] {
                exchange(&mut h, body);
            }
            hold(&mut h);
            h.pump();
            assert_eq!(outcome(&h), not_sent(Busy));
            assert_eq!(submit(&mut h, RestartController), Err(NotSent(Busy)));
            assert_eq!(sent(&h, "FR"), 0);
        }
    }
}

/// "Reading lost", the `$GE` then the `$GS`.
#[test]
fn scenario_reading_of_the_restart_lost() {
    for read in ["GE", "GS"] {
        for reply in [
            Override::Mute,
            Override::BareNak,
            Override::Nk(""),
            Override::Ok("what"),
        ] {
            let mut h = ready(|_| {});
            h.ctl.override_next(read, reply.clone());
            submit(&mut h, RestartController).unwrap();
            h.advance(3000);
            assert_eq!(outcome(&h), not_sent(StateUnknown), "{read} {reply:?}");
            h.advance(10_000);
            assert_eq!(sent(&h, "FR"), 0);
        }
    }
}

/// "Charge that starts after the reading", and other news of the state (I1).
#[test]
fn scenario_restart_and_a_state_after_the_reading() {
    for (at, reason) in [
        ("AT 03 03 16 0140", ChargeInProgress),
        ("AT 03 03 16 0000", ChargeInProgress),
        ("AT 04 04 16 0100", VehicleConnected),
        ("AT 06 02 16 0180", VehicleConnected),
        ("AT 00 00 16 0000", StateUnknown),
    ] {
        let mut h = ready(|_| {});
        accept(&mut h, RestartController);
        exchange(&mut h, "GE");
        exchange(&mut h, "GS");
        h.receive(&line(at));
        h.pump();
        assert_eq!(outcome(&h), not_sent(reason), "{at}");
        assert_eq!(sent(&h, "FR"), 0);
    }
    // Before the reading, they do not count, and the older state does not either.
    let mut h = ready(|_| {});
    h.ctl.state = 0x03;
    submit(&mut h, RestartController).unwrap();
    assert_eq!(outcome(&h), not_sent(ChargeInProgress));
    // A frame in between, or a late turn: read again.
    let mut h = ready(|_| {});
    accept(&mut h, RestartController);
    exchange(&mut h, "GE");
    exchange(&mut h, "GS");
    h.now += 51;
    h.ctl.state = 0x03;
    h.pump();
    assert_eq!(outcome(&h), not_sent(ChargeInProgress));
}

/// "Overheating without a vehicle": deaf 5 s at a time, whatever the moment of the request.
#[test]
fn scenario_overheating_without_a_vehicle() {
    let mut restarted = 0;
    for phase_ms in (0..5000).step_by(130) {
        let mut h = ready(|_| {});
        let at = h.ctl.enter_fault(h.now, 0x0A);
        h.inject(&at);
        // It reads one frame, then sleeps for 5 s.
        let mut asked = None;
        let start = h.now;
        for tick in 0..3000 {
            let t = tick * 10;
            h.ctl.mute = t % 5000 >= 20;
            if t >= phase_ms && asked.is_none() {
                asked = Some(h.now);
                let accepted = submit(&mut h, RestartController);
                if accepted.is_err() {
                    assert_eq!(accepted, Err(NotSent(LinkNotReady)));
                    break;
                }
            }
            h.advance(10);
            if outcome(&h).is_some() {
                break;
            }
        }
        assert!(h.link.installer.pending_none(), "phase {phase_ms}");
        if let Some((at, ended)) = h.installer_outcomes.last() {
            let limit = if *ended == Unknown { 23_000 } else { 3_000 };
            assert!(*at <= asked.unwrap_or(start) + limit, "{ended:?}");
            assert!(matches!(ended, Unknown | NotSent(_)), "{ended:?}");
            restarted += usize::from(*ended == Unknown);
        }
    }
    assert!(restarted < 39, "most lose a reading: {restarted}");
}

/// The restart of the console, and that of the installer: neither counts for the other.
#[test]
fn scenario_the_console_restart_is_unchanged() {
    let mut h = ready(|_| {});
    submit(&mut h, RestartController).unwrap();
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    assert_eq!(outcome(&h), Some(Applied));
    h.advance(10_000);
    let id = h.console("$FR").unwrap();
    assert_eq!(h.console_bodies(), ["FR"], "within the 60 s of the other");
    assert_eq!(h.console_outcome(id), None);
    // It waits for its own 10 s.
    h.advance(9_999);
    assert_eq!(h.console_outcome(id), None);
    h.advance(1);
    assert!(h.console_outcome(id).is_some());
    h.advance(41_000);
    submit(&mut h, RestartController).unwrap();
    assert_eq!(sent(&h, "FR"), 2);
    assert_eq!(h.console_bodies(), ["FR"]);
}

/// "Vehicle plugged in, paused": `$FS` first, whatever the boot shows.
#[test]
fn scenario_restart_of_a_paused_vehicle() {
    for asleep_at_start in [false, true] {
        let mut h = asleep(|c| {
            c.ev_flag = true;
            c.awake_state = 0x02;
        });
        submit(&mut h, RestartController).unwrap();
        h.advance(1000);
        let from = h.sent.len();
        let boot = h.ctl.boot(h.now, asleep_at_start);
        h.inject(&boot);
        assert_eq!(h.bodies_from(from)[0], "FS");
        assert_eq!(outcome(&h), Some(Applied));
        let own = |c: Cause| matches!(c, Cause::Button | Cause::Console);
        assert!(!h.ctl.transitions.iter().any(|t| own(t.cause)));
    }
}
