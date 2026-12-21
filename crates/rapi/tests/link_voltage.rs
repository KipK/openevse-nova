//! Scenarios of the `rapi-link` delta of change `m2-grid-voltage` (task 1.5): the controller
//! voltage follows the effective voltage (`Link::set_voltage`), the re-send rule, the
//! value carried by the `$SV` operation, the voltage check reference and its loop breaker.
//! Every emitted frame is checked by the harness (L1, L2, L6, L7, L8); where the `$GG`
//! voltage is the only lost-reboot detector (boot lock disabled, no charge), the
//! independent `voltage::Model` also predicts every detection (L3, L4, L5).
mod link_support;

use link_support::voltage::Model;
use link_support::{line, FakeController, FrameHook, Harness, Override};
use rapi::link::{Health, LinkConfig, LinkEvent, Start, TargetKind};

const RUN_16: TargetKind = TargetKind::Run {
    current_a: 16,
    start: Start::Unlock,
};

fn run(current_a: u8) -> TargetKind {
    TargetKind::Run {
        current_a,
        start: Start::Unlock,
    }
}

/// Idle controller with the boot lock disabled, so the `$GG` voltage is the only
/// lost-reboot detector; Nova's voltage (the reference after the resync) is `nominal_mv`.
fn harness(nominal_mv: u32) -> Harness {
    let mut ctl = FakeController::idle_v9();
    ctl.boot_lock_enabled = false;
    let mut h = Harness::new(
        LinkConfig {
            voltage_mv: nominal_mv,
            ..LinkConfig::default()
        },
        ctl,
    );
    h.core = Some(RUN_16);
    h.voltage_model = Some(Model::default());
    h.start();
    assert_eq!(h.link.health(), Health::Up);
    h
}

fn index_of(h: &Harness, from: usize, body: &str) -> Option<usize> {
    h.sent[from..]
        .iter()
        .position(|s| s.body == body)
        .map(|i| i + from)
}

fn svs(h: &Harness, from: usize) -> Vec<&str> {
    h.bodies_from(from)
        .into_iter()
        .filter(|b| b.starts_with("SV"))
        .collect()
}

fn lost_reboots(h: &Harness) -> usize {
    h.events
        .iter()
        .filter(|e| e.event == LinkEvent::ControllerRebooted { lost_notice: true })
        .count()
}

/// Index of the first lost-reboot event after `events_from`, and the first frame after it.
fn lost_reboot_after(h: &Harness, events_from: usize) -> Option<(usize, usize)> {
    h.events[events_from..]
        .iter()
        .position(|e| e.event == LinkEvent::ControllerRebooted { lost_notice: true })
        .map(|i| (i + events_from, h.events[i + events_from].sent_before))
}

/// Advance until `body` is sent after `from`; its index.
fn wait_for(h: &mut Harness, from: usize, body: &str, max_ms: u64) -> usize {
    h.advance_until(max_ms, |h| index_of(h, from, body).is_some());
    index_of(h, from, body).unwrap()
}

/// The effective voltage becomes `mv`; returns the index of the synced `$SV` that carries
/// it (answered by the fake, unless an override says otherwise).
fn resend(h: &mut Harness, mv: u32, body: &str) -> usize {
    h.set_voltage(mv);
    let from = h.sent.len();
    wait_for(h, from, body, 40_000)
}

/// A silent reboot: the controller restarts and its `$AB` is lost.
fn silent_reboot(h: &mut Harness) {
    let _lost = h.ctl.reboot(h.now, h.ctl.awake_state);
}

fn finish(h: &Harness) {
    if let Some(m) = &h.voltage_model {
        m.finish();
    }
}

// ------------------------------------------------- The controller voltage follows the input

#[test]
fn scenario_measured_voltage_arrives() {
    let mut h = harness(230_000);
    assert_eq!(svs(&h, 0), ["SV 229999"], "resync SV, a default minus 1 mV");
    h.advance(40_000);
    assert_eq!(h.ctl.voltage_mv, 229_999);
    let from = h.sent.len();
    h.set_voltage(236_400);
    let sv = wait_for(&mut h, from, "SV 236400", 2000);
    let gg = index_of(&h, from, "GG").expect("a GG after the change");
    assert_eq!(sv, gg + 1, "right after the next GG reply (229999 mV)");
    assert_eq!(h.sent[sv].at_ms, h.sent[gg].at_ms);
    assert_eq!(h.ctl.voltage_mv, 236_400);
    h.advance(5000);
    assert_eq!(lost_reboots(&h), 0);
    finish(&h);
}

#[test]
fn scenario_small_change() {
    let mut h = harness(231_000);
    h.advance(31_000);
    resend(&mut h, 236_400, "SV 236400");
    let from = h.sent.len();
    h.set_voltage(236_900);
    h.advance(120_000);
    assert!(svs(&h, from).is_empty(), "{:?}", svs(&h, from));
    finish(&h);
}

#[test]
fn scenario_back_to_the_nominal_voltage() {
    let mut h = harness(230_000);
    h.advance(31_000);
    let measured = resend(&mut h, 236_400, "SV 236400");
    let from = h.sent.len();
    // The installer stores new MQTT settings: the charger hands the nominal voltage back.
    h.set_voltage(230_000);
    let sv = wait_for(&mut h, from, "SV 229999", 40_000);
    assert!(h.sent[sv].at_ms >= h.sent[measured].at_ms + 30_000);
    assert_eq!(h.sent[sv - 1].body, "GG");
    assert_eq!(svs(&h, from), ["SV 229999"], "once");
    finish(&h);
}

#[test]
fn scenario_never_answered_sv() {
    let mut h = harness(231_000);
    h.advance(31_000);
    for _ in 0..3 {
        h.ctl.override_next("SV", Override::Mute);
    }
    let from = h.sent.len();
    h.set_voltage(236_400);
    h.advance(200_000);
    assert_eq!(svs(&h, from), ["SV 236400"; 3]);
    assert_eq!(h.ctl.pending_overrides(), 0);
    assert_eq!(h.link.health(), Health::Up, "the polls are answered");
    // The check is off until the next resync: a silent reboot goes unseen by `$GG`.
    silent_reboot(&mut h);
    h.advance(10_000);
    assert_eq!(lost_reboots(&h), 0);
    assert!(svs(&h, from).len() == 3);
    // The next resync sends the effective voltage, and re-sends work again.
    let ab = h.ctl.reboot(h.now, 0x01);
    let resync = h.sent.len();
    h.inject(&ab);
    assert_eq!(svs(&h, resync), ["SV 236400"]);
    h.advance(31_000);
    resend(&mut h, 238_000, "SV 238000");
    finish(&h);
}

#[test]
fn scenario_voltmeter_build() {
    let mut ctl = FakeController::idle_v9();
    ctl.voltmeter = true;
    let mut h = Harness::started(ctl, Some(RUN_16));
    assert_eq!(
        svs(&h, 0),
        ["SV 229999"],
        "answered $NK with its sequence id"
    );
    h.set_voltage(236_400);
    h.advance(120_000);
    assert_eq!(svs(&h, 0).len(), 1, "no SV until the next resync");
    let ab = h.ctl.reboot(h.now, 0x01);
    let resync = h.sent.len();
    h.inject(&ab);
    h.advance(120_000);
    assert_eq!(svs(&h, resync), ["SV 236400"], "the resync one only");
}

// ------------------------------------------------- Re-sends are spaced and yield to control

#[test]
fn scenario_rapid_changes() {
    let mut h = harness(231_000);
    h.advance(31_000);
    let accepted = resend(&mut h, 236_400, "SV 236400");
    let accepted_ms = h.sent[accepted].at_ms;
    h.advance(10_000);
    let from = h.sent.len();
    // 240000 mV is a controller default: sent as 239999 (spec "never a controller default").
    h.set_voltage(240_000);
    let sv = wait_for(&mut h, from, "SV 239999", 30_000);
    let at = h.sent[sv].at_ms;
    assert!(at >= accepted_ms + 30_000, "20 s later: {at}");
    assert!(
        at <= accepted_ms + 30_000 + 1000,
        "at the first GG then: {at}"
    );
    assert_eq!(svs(&h, from), ["SV 239999"]);
    finish(&h);
}

#[test]
fn scenario_rapid_changes_moved_back_within_1000_mv() {
    let mut h = harness(231_000);
    h.advance(31_000);
    resend(&mut h, 236_400, "SV 236400");
    h.advance(10_000);
    let from = h.sent.len();
    h.set_voltage(240_000);
    h.advance(5000);
    h.set_voltage(236_900);
    h.advance(60_000);
    assert!(svs(&h, from).is_empty(), "{:?}", svs(&h, from));
    finish(&h);
}

#[test]
fn scenario_unanswered_sv_is_re_sent_unchanged() {
    let mut h = harness(231_000);
    h.advance(31_000);
    h.ctl.override_next("SV", Override::Mute);
    let timed_out = resend(&mut h, 236_400, "SV 236400");
    let timed_out_ms = h.sent[timed_out].at_ms;
    h.advance(3000);
    let from = h.sent.len();
    h.set_voltage(240_000);
    let retry = wait_for(&mut h, from, "SV 236400", 40_000);
    assert!(h.sent[retry].at_ms >= timed_out_ms + 30_000);
    assert_eq!(
        index_of(&h, from, "SV 239999"),
        None,
        "not before the retry"
    );
    let next = wait_for(&mut h, retry + 1, "SV 239999", 40_000);
    assert!(h.sent[next].at_ms >= h.sent[retry].at_ms + 30_000);
    assert_eq!(svs(&h, from), ["SV 236400", "SV 239999"]);
    assert_eq!(h.ctl.voltage_mv, 239_999);
    finish(&h);
}

/// A `$GG` held in flight; then `prepare` hands the link its inputs and the reply matching
/// the reference (231000 mV) arrives. Returns the index of the first frame after it.
fn gg_reply_with(h: &mut Harness, prepare: impl FnOnce(&mut Harness)) -> usize {
    h.ctl.override_next("GG", Override::Mute);
    h.advance_until(2000, |h| h.ctl.pending_overrides() == 0);
    let gg = h.sent.last().unwrap().clone();
    assert_eq!(gg.body, "GG");
    prepare(h);
    let from = h.sent.len();
    h.inject(&line(&format!("OK 0 231000 :{:02X}", gg.seq)));
    from
}

#[test]
fn scenario_control_first() {
    let mut h = harness(231_000);
    h.advance(31_000);
    let from = gg_reply_with(&mut h, |h| {
        h.set_voltage(236_400);
        h.core = Some(run(10));
        h.set_target_only(run(10));
    });
    let sc = index_of(&h, from, "SC 10 V").expect("SC sent");
    let sv = wait_for(&mut h, from, "SV 236400", 3000);
    assert_eq!(sc, from, "SC 10 V first: {:?}", h.bodies_from(from));
    assert!(sc < sv);
    finish(&h);
}

// ------------------------------------------------- Never a controller default

#[test]
fn scenario_whole_volt_measured_voltage() {
    let mut h = harness(231_000);
    h.advance(31_000);
    resend(&mut h, 240_000, "SV 239999");
    assert_eq!(h.ctl.voltage_mv, 239_999);
    h.advance(5000);
    assert_eq!(lost_reboots(&h), 0, "GG 239999 detects nothing");
    let events = h.events.len();
    // The controller back at its 240000 mV default.
    h.ctl.voltage_mv = 240_000;
    h.ctl.voltage_from_nova = false;
    h.advance(1500);
    let (_, at) = lost_reboot_after(&h, events).expect("GG 240000 is a lost reboot");
    assert_eq!(h.sent[at - 1].body, "GG");
    finish(&h);
}

#[test]
fn scenario_nominal_voltage_at_a_default() {
    let h = harness(230_000);
    assert_eq!(svs(&h, 0), ["SV 229999"]);
    assert_eq!(h.ctl.voltage_mv, 229_999);
    // The configured value is unchanged: it is what the energy meter uses (task 1.3).
    assert_eq!(h.link.config().voltage_mv, 230_000);
    finish(&h);
}

#[test]
fn scenario_controller_default_is_never_the_reference() {
    let mut h = harness(240_000);
    assert_eq!(svs(&h, 0), ["SV 239999"]);
    h.advance(3000);
    silent_reboot(&mut h);
    h.advance(1500);
    let (_, at) = lost_reboot_after(&h, 0).expect("GG 240000 is a lost reboot");
    assert_eq!(h.sent[at - 1].body, "GG");
    assert_eq!(h.bodies_from(at)[..2], ["SC 16 V", "GV"]);
    h.advance(5000);
    assert_eq!(svs(&h, at), ["SV 239999"]);
    finish(&h);
}

// ------------------------------------------------- A synced SV follows a matching GG

#[test]
fn scenario_reboot_just_before_a_re_send() {
    let mut h = harness(231_000);
    h.advance(35_000);
    h.before_frame = Some(("GG", FrameHook::SilentReboot));
    h.set_voltage(236_400);
    h.advance(1500);
    let (_, at) = lost_reboot_after(&h, 0).expect("lost reboot detected");
    assert_eq!(h.sent[at - 1].body, "GG");
    let gv = index_of(&h, at, "GV").expect("resync");
    let before: Vec<&str> = h.bodies()[..gv]
        .iter()
        .copied()
        .filter(|b| b.starts_with("SV"))
        .collect();
    assert_eq!(before, ["SV 231000"], "no SV 236400 before the resync");
    assert_eq!(h.bodies_from(at)[..2], ["SC 16 V", "GV"]);
    h.advance(1000);
    assert_eq!(
        svs(&h, gv),
        ["SV 236400"],
        "the resync sends the effective voltage"
    );
    finish(&h);
}

#[test]
fn scenario_window_closed_by_a_control_command() {
    let mut h = harness(231_000);
    h.advance(31_000);
    h.set_voltage(236_400);
    let from = gg_reply_with(&mut h, |h| {
        h.core = Some(run(10));
        h.set_target_only(run(10));
    });
    assert_eq!(h.sent[from].body, "SC 10 V");
    let sv = wait_for(&mut h, from, "SV 236400", 3000);
    assert_ne!(sv, from + 1, "not in the slot the SC took");
    assert_eq!(h.sent[sv - 1].body, "GG", "after the next matching GG");
    assert!(sv > index_of(&h, from + 1, "GG").unwrap());
    finish(&h);
}

// ------------------------------------------------- Loop breaker

#[test]
fn scenario_controller_does_not_echo_sv() {
    let mut ctl = FakeController::idle_v9();
    ctl.boot_lock_enabled = false;
    ctl.sv_whole_volts = true;
    let cfg = LinkConfig {
        voltage_mv: 236_437,
        ..LinkConfig::default()
    };
    let mut h = Harness::new(cfg, ctl);
    h.core = Some(RUN_16);
    h.start();
    h.advance(10_000);
    assert_eq!(h.ctl.voltage_mv, 236_000);
    assert_eq!(lost_reboots(&h), 2, "two detections, then the breaker");
    let first = h
        .events
        .iter()
        .find(|e| e.event == LinkEvent::ControllerRebooted { lost_notice: true });
    let second = h
        .events
        .iter()
        .rfind(|e| e.event == LinkEvent::ControllerRebooted { lost_notice: true });
    assert!(second.unwrap().at_ms - first.unwrap().at_ms <= 60_000);
    assert!(h.link.snapshot().voltage_check_disabled, "warning exposed");
    let from = h.sent.len();
    h.set_voltage(238_000);
    h.advance(300_000);
    assert_eq!(
        lost_reboots(&h),
        2,
        "no further lost reboot from the voltage"
    );
    assert!(svs(&h, from).is_empty(), "no synced SV while disabled");
    assert_eq!(h.link.health(), Health::Up);
    // For every later controller boot: the resync sends `$SV`, the check stays off.
    let ab = h.ctl.reboot(h.now, 0x01);
    let resync = h.sent.len();
    h.inject(&ab);
    h.advance(60_000);
    assert_eq!(svs(&h, resync), ["SV 238000"]);
    assert_eq!(lost_reboots(&h), 2);
    assert!(h.link.snapshot().voltage_check_disabled);
    // Until Nova restarts: the new run detects again (and trips again, the controller
    // still rounding).
    h.restart_nova();
    assert_eq!(lost_reboots(&h), 4, "{:?}", h.bodies());
}

#[test]
fn scenario_two_detections_far_apart() {
    let mut h = harness(231_000);
    for _ in 0..3 {
        h.advance(600_000);
        let events = h.events.len();
        silent_reboot(&mut h);
        h.advance(1500);
        assert!(lost_reboot_after(&h, events).is_some(), "detected");
        assert!(!h.link.snapshot().voltage_check_disabled);
    }
    assert_eq!(lost_reboots(&h), 3, "still enabled");
    finish(&h);
}

// ------------------------------------------------- The check follows the accepted value

#[test]
fn scenario_bare_nak_on_sv() {
    let mut h = harness(231_000);
    h.advance(31_000);
    h.ctl.override_next("SV", Override::BareNak);
    resend(&mut h, 236_400, "SV 236400");
    h.advance(5000);
    assert_eq!(h.ctl.voltage_mv, 231_000, "GG reports 231000");
    // As if the controller had run it: GG reports 236400.
    h.ctl.voltage_mv = 236_400;
    h.advance(5000);
    assert_eq!(lost_reboots(&h), 0, "no reboot from either value");
    silent_reboot(&mut h);
    h.advance(1500);
    assert_eq!(lost_reboots(&h), 1, "the check stays enabled");
    finish(&h);
}

#[test]
fn scenario_reading_after_the_new_value_is_accepted() {
    let mut h = harness(231_000);
    h.advance(31_000);
    let sv = resend(&mut h, 236_400, "SV 236400");
    h.advance(10_000);
    assert!(h.bodies_from(sv).iter().filter(|b| **b == "GG").count() >= 5);
    assert_eq!(h.ctl.voltage_mv, 236_400);
    assert_eq!(lost_reboots(&h), 0);
    finish(&h);
}

#[test]
fn scenario_value_changes_while_sv_waits() {
    let mut h = harness(231_000);
    h.advance(31_000);
    // Run by the controller, its reply held back.
    h.ctl.override_next("SV", Override::ReplyLost);
    h.set_voltage(236_400);
    let from = h.sent.len();
    h.advance_until(2000, |h| index_of(h, from, "SV 236400").is_some());
    let sv = h.sent.last().unwrap().clone();
    assert_eq!(sv.body, "SV 236400");
    h.set_voltage(240_000);
    h.inject(&line(&format!("OK :{:02X}", sv.seq)));
    h.advance(10_000);
    assert_eq!(h.ctl.voltage_mv, 236_400, "GG replies report 236400");
    assert_eq!(lost_reboots(&h), 0, "the reference is 236400");
    // And 240000 is sent 30 s after the frame, as 239999.
    let next = wait_for(&mut h, from, "SV 239999", 30_000);
    assert!(h.sent[next].at_ms >= sv.at_ms + 30_000);
    finish(&h);
}

#[test]
fn scenario_reboot_after_a_voltage_change() {
    let mut h = harness(231_000);
    h.advance(31_000);
    resend(&mut h, 236_400, "SV 236400");
    h.advance(3000);
    silent_reboot(&mut h);
    h.advance(1500);
    let (_, at) = lost_reboot_after(&h, 0).expect("GG 240000 is a lost reboot");
    assert_eq!(h.sent[at - 1].body, "GG");
    assert_eq!(h.bodies_from(at)[..2], ["SC 16 V", "GV"]);
    finish(&h);
}

#[test]
fn scenario_service_level_change_without_a_reboot() {
    let mut h = harness(231_000);
    h.advance(31_000);
    resend(&mut h, 236_400, "SV 236400");
    h.advance(3000);
    assert_eq!(h.ctl.capacity_a, 16);
    h.ctl.change_service_level();
    assert_eq!((h.ctl.voltage_mv, h.ctl.capacity_a), (240_000, 32));
    h.advance(1500);
    let (_, at) = lost_reboot_after(&h, 0).expect("handled as a lost reboot");
    assert_eq!(h.sent[at - 1].body, "GG");
    assert_eq!(h.bodies_from(at)[..2], ["SC 16 V", "GV"]);
    h.advance(3000);
    assert_eq!(svs(&h, at), ["SV 236400"]);
    assert_eq!(h.ctl.capacity_a, 16);
    finish(&h);
}

#[test]
fn scenario_timed_out_sv() {
    // Lost before the controller ran it (GG 231000), and after (GG 236400).
    for (o, shown_mv) in [(Override::Mute, 231_000), (Override::ReplyLost, 236_400)] {
        let mut h = harness(231_000);
        h.advance(31_000);
        h.ctl.override_next("SV", o);
        resend(&mut h, 236_400, "SV 236400");
        h.advance(10_000);
        assert_eq!(h.ctl.voltage_mv, shown_mv);
        assert_eq!(lost_reboots(&h), 0, "GG {shown_mv}");
        finish(&h);
    }
}

#[test]
fn scenario_reboot_after_a_timed_out_sv() {
    let mut h = harness(231_000);
    h.advance(31_000);
    h.ctl.override_next("SV", Override::Mute);
    resend(&mut h, 236_400, "SV 236400");
    h.advance(5000);
    silent_reboot(&mut h);
    h.advance(1500);
    let (_, at) = lost_reboot_after(&h, 0).expect("GG 240000 is a lost reboot");
    assert_eq!(h.sent[at - 1].body, "GG");
    finish(&h);
}

#[test]
fn scenario_rejected_sv_after_the_resync() {
    let mut h = harness(231_000);
    h.advance(31_000);
    h.ctl.override_next("SV", Override::Nk(""));
    resend(&mut h, 236_400, "SV 236400");
    let from = h.sent.len();
    h.advance(5000);
    silent_reboot(&mut h);
    h.advance(60_000);
    assert_eq!(
        lost_reboots(&h),
        0,
        "no reboot detected from the GG voltage"
    );
    assert!(svs(&h, from).is_empty(), "no SV until the next resync");
    let ab = h.ctl.reboot(h.now, 0x01);
    let resync = h.sent.len();
    h.inject(&ab);
    assert_eq!(svs(&h, resync), ["SV 236400"], "the next resync");
    h.advance(3000);
    silent_reboot(&mut h);
    h.advance(1500);
    assert_eq!(lost_reboots(&h), 1, "the check is on again");
    finish(&h);
}

/// Holds the next `$GG` in flight, makes a `$SV` due (236400 mV against 231000), and
/// returns that `$GG` reply's bytes (matching) and the index of the first frame after it.
fn held_matching_gg(h: &mut Harness) -> (Vec<u8>, usize) {
    h.ctl.override_next("GG", Override::Mute);
    h.advance_until(2000, |h| h.ctl.pending_overrides() == 0);
    let gg = h.sent.last().unwrap().clone();
    assert_eq!(gg.body, "GG");
    h.set_voltage(236_400);
    (line(&format!("OK 0 231000 :{:02X}", gg.seq)), h.sent.len())
}

/// Review of 1.5: a boot report (`$AT 00` with the lock flag) received with the matching
/// `$GG` reply shows a reset after that reply: no `$SV` goes to the rebooting controller,
/// the next reading is a lost reboot and the resync sends the voltage.
#[test]
fn boot_report_with_the_matching_gg_reply_holds_the_sv() {
    let mut h = harness(231_000);
    // The boot report is a lost-reboot detector of its own: outside the model's scope.
    h.voltage_model = None;
    h.advance(31_000);
    let (mut rx, from) = held_matching_gg(&mut h);
    rx.extend(line("AT 00 01 16 4000"));
    h.inject(&rx);
    assert_ne!(h.sent.get(from).map(|s| s.body.as_str()), Some("SV 236400"));
    h.advance(10_000);
    let gv = index_of(&h, from, "GV").expect("lost reboot handled");
    let sv = index_of(&h, from, "SV 236400").expect("resync SV");
    assert!(gv < sv, "{:?}", h.bodies_from(from));
}

/// Review of 1.5: the slot after a matching `$GG` reply lasts `SV_WINDOW_MS`; a frame asked
/// for later (a stalled turn) is not a `$SV`, which waits for the next matching reply.
#[test]
fn late_poll_after_a_matching_gg_reply_sends_no_sv() {
    let mut h = harness(231_000);
    h.advance(31_000);
    let (rx, from) = held_matching_gg(&mut h);
    h.receive(&rx);
    // The runtime asks for the next frame 500 ms later.
    h.now += 500;
    h.ctl.tick(h.now);
    h.pump();
    assert_ne!(h.sent.get(from).map(|s| s.body.as_str()), Some("SV 236400"));
    let sv = wait_for(&mut h, from, "SV 236400", 3000);
    assert!(sv > from, "{:?}", h.bodies_from(from));
    assert_eq!(h.sent[sv - 1].body, "GG");
    assert_eq!(h.sent[sv].at_ms, h.sent[sv - 1].at_ms);
    finish(&h);
}

/// The window bound itself: a `$SV` taken within `SV_WINDOW_MS` of the reply goes.
#[test]
fn poll_within_the_window_after_a_matching_gg_reply_sends_the_sv() {
    let mut h = harness(231_000);
    h.advance(31_000);
    let (rx, from) = held_matching_gg(&mut h);
    h.receive(&rx);
    h.now += link_support::SV_WINDOW_MS;
    h.ctl.tick(h.now);
    h.pump();
    assert_eq!(h.sent[from].body, "SV 236400");
    finish(&h);
}
