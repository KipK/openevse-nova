//! Scenarios of the change `m4-controller-display`, task 1.1: the display commands (delta
//! `rapi-link`, design D2 to D5). Every frame is also judged by the harness: the rules of
//! `link_support::display`, and that no other frame was due when a display command left. L1.
mod link_support;

use link_support::display::changing_screen;
use link_support::{line, FakeController, Harness, Override};
use proptest::prelude::*;
use rapi::link::{
    Health, LinkConfig, LinkEvent, PollPeriods, Screen, ScreenText, Start, TargetKind,
};

const RUN_16: TargetKind = TargetKind::Run {
    current_a: 16,
    start: Start::Unlock,
};
const REPLY_TIMEOUT_MS: u64 = 2000;
const IN_MENU: u16 = 0x0800;

const GREEN: u8 = 2;
const READY: [&str; 2] = ["Ready       16 A", "192.168.1.42"];
/// What takes the display over with [`READY`], one frame every 250 ms: a sixth space goes to
/// another frame.
const TAKE_OVER: [&str; 5] = [
    "F0 0",
    "FP 0 0 Ready     ",
    "FP 10 0   16 A",
    "FP 0 1 192.168.1.42    ",
    "FB 2",
];
const TAKE_OVER_MS: u64 = 1000;

fn nova(lines: [&str; 2], colour: u8) -> Screen {
    Screen::Nova(ScreenText::new(lines, colour))
}

/// The screen wanted from the next turn on.
fn want(h: &mut Harness, screen: Screen) {
    h.display.screen = Some(Box::new(move |_| screen));
}

/// Synced at t = 0 with `screen` wanted.
fn started(ctl: FakeController, screen: Screen) -> Harness {
    let mut h = Harness::new(LinkConfig::default(), ctl);
    h.core = Some(RUN_16);
    want(&mut h, screen);
    h.start();
    h
}

/// [`READY`] shown whole at 1000 ms; at 1250 ms the next display command may leave.
fn ready() -> Harness {
    let mut h = started(FakeController::charging_v9(), nova(READY, GREEN));
    h.advance(TAKE_OVER_MS + 250);
    assert_eq!(h.display.bodies(), TAKE_OVER);
    h
}

fn display_from(h: &Harness, index: usize) -> Vec<(u64, &str)> {
    h.display.sent[index..]
        .iter()
        .map(|s| (s.at_ms, s.body.as_str()))
        .collect()
}

fn display_bodies_from(h: &Harness, index: usize) -> Vec<&str> {
    h.display.bodies().split_off(index)
}

/// Every frame that the controller received since `ms`, in order.
fn received_since(h: &Harness, ms: u64) -> Vec<&str> {
    let since = h.ctl.log.iter().filter(|(at, _)| *at >= ms);
    since.map(|(_, body)| body.as_str()).collect()
}

fn others(h: &Harness) -> Vec<(u64, &str)> {
    h.sent.iter().map(|s| (s.at_ms, s.body.as_str())).collect()
}

/// The controller goes to `state` with `vflags`, and says so.
fn enter(h: &mut Harness, state: u8, vflags: u16) {
    h.ctl.state = state;
    h.ctl.extra_vflags = vflags;
    h.inject(&line(&format!("AT {state:02x} 01 16 {vflags:04x}")));
}

// ---------------------------------------------------------------- what is sent

#[test]
fn a_display_is_taken_over_in_order_250_ms_apart() {
    let mut h = started(FakeController::charging_v9(), nova(READY, GREEN));
    h.advance(TAKE_OVER_MS);
    let times: Vec<u64> = h.display.sent.iter().map(|s| s.at_ms).collect();
    assert_eq!(times, [0, 250, 500, 750, 1000]);
    assert_eq!(h.display.bodies(), TAKE_OVER);
    assert_eq!(
        h.ctl.display.text(),
        ["Ready       16 A", "192.168.1.42    "]
    );
    assert!(!h.ctl.display.by_controller);
    assert_eq!(h.ctl.display.colour, GREEN);
}

#[test]
fn nothing_is_sent_before_the_first_screen() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(120_000);
    assert!(h.display.sent.is_empty());
    h.display.screen = Some(changing_screen(3));
    h.advance(1);
    assert_eq!(h.display.bodies(), ["F0 0"]);
}

#[test]
fn a_run_of_more_than_5_spaces_takes_several_frames() {
    let mut h = ready();
    let from = h.display.sent.len();
    want(&mut h, nova(["A      B", ""], GREEN));
    h.advance(3000);
    assert_eq!(
        display_bodies_from(&h, from),
        [
            // The seventh character is a blank in the old text too.
            "FP 0 0 A     ",
            "FP 7 0 B     ",
            "FP 13 0    ",
            "FP 0 1      ",
            "FP 5 1      ",
            "FP 10 1   ",
        ]
    );
    let blank = " ".repeat(16);
    assert_eq!(h.ctl.display.text(), ["A      B        ", blank.as_str()]);
}

#[test]
fn a_screen_holds_only_what_a_frame_can_carry() {
    let text = ScreenText::new(["Été $5 ^ * : ~ \u{7f}12", "0123456789abcdefgh"], 9);
    let sendable = ScreenText::new(["?t? ?5 ? ? : ~ ?", "0123456789abcdef"], 7);
    assert_eq!(text, sendable);
}

proptest! {
    /// Whatever the texts, each one is shown whole, blanks included.
    #[test]
    fn any_text_is_shown(
        texts in prop::collection::vec(("[ -~é]{0,20}", "[ A:]{0,16}", 0u8..=7), 1..4),
    ) {
        let mut h = ready();
        for (first, second, colour) in &texts {
            want(&mut h, nova([first, second], *colour));
            h.advance(12 * 250);
            let expected = [first, second].map(|text| {
                let sendable = text.replace(['$', '^', '*', 'é'], "?");
                format!("{:16}", sendable.chars().take(16).collect::<String>())
            });
            prop_assert_eq!(h.ctl.display.text(), expected);
            prop_assert_eq!(h.ctl.display.colour, *colour);
        }
    }
}

#[test]
fn scenario_one_figure_changes() {
    let mut h = ready();
    want(&mut h, nova(["Charging  15.8 A", READY[1]], GREEN));
    h.advance(1000);
    let from = h.display.sent.len();
    want(&mut h, nova(["Charging  15.2 A", READY[1]], GREEN));
    h.advance(1000);
    assert_eq!(display_bodies_from(&h, from), ["FP 13 0 2"]);
}

#[test]
fn a_colour_alone_is_one_frame() {
    let mut h = ready();
    want(&mut h, nova(READY, 0));
    h.advance(1000);
    assert_eq!(display_bodies_from(&h, TAKE_OVER.len()), ["FB 0"]);
}

#[test]
fn scenario_nothing_changes() {
    let mut h = started(FakeController::charging_v9(), nova(READY, GREEN));
    h.advance(TAKE_OVER_MS + 50_000);
    assert_eq!(h.display.bodies(), TAKE_OVER);
    // Then everything again, whatever the controller shows by now.
    h.ctl.display.draw();
    h.advance(9000 + TAKE_OVER_MS);
    let repeat = display_from(&h, TAKE_OVER.len());
    assert_eq!(repeat[0], (60_000, "F0 0"));
    assert_eq!(display_bodies_from(&h, TAKE_OVER.len()), TAKE_OVER);
    assert_eq!(h.ctl.display.text()[0], READY[0]);
}

#[test]
fn a_screen_that_never_settles_is_written_whole_every_60_s_too() {
    let mut h = started(FakeController::charging_v9(), nova(READY, GREEN));
    h.display.screen = Some(changing_screen(7));
    h.advance(60_000);
    assert_eq!(display_from(&h, h.display.sent.len() - 1)[0].1, "F0 0");
}

// ---------------------------------------------------------------- the last in the pick

#[test]
fn scenario_pause_during_a_redraw() {
    let mut h = started(FakeController::charging_v9(), nova(READY, GREEN));
    h.advance(249);
    // The pause and the first line are due at the same time.
    h.now = 250;
    h.core = Some(TargetKind::Pause);
    h.set_target_only(TargetKind::Pause);
    h.advance(0);
    h.pump();
    assert_eq!(received_since(&h, 250)[..2], ["FS", TAKE_OVER[1]]);
}

#[test]
fn a_pause_during_a_display_exchange_is_the_next_frame() {
    let mut h = started(FakeController::charging_v9(), nova(READY, GREEN));
    h.ctl.override_next("FP", Override::Mute);
    h.advance(300);
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    h.advance(3000);
    let after: Vec<_> = h.ctl.log.iter().filter(|(at, _)| *at >= 250).collect();
    assert_eq!(after[0], &(250, TAKE_OVER[1].to_string()));
    assert_eq!(after[1], &(250 + REPLY_TIMEOUT_MS, "FS".to_string()));
}

#[test]
fn scenario_poll_due() {
    // The `$GG` of every second and a display command are due together.
    let mut h = started(FakeController::charging_v9(), nova(READY, GREEN));
    h.display.screen = Some(changing_screen(5));
    h.advance(10_000);
    for second in 1..=10 {
        let at: Vec<&(u64, String)> = h
            .ctl
            .log
            .iter()
            .filter(|(t, _)| *t == second * 1000)
            .collect();
        let is_text = |f: &&&(u64, String)| {
            f.1.starts_with("FP") || f.1.starts_with("F0") || f.1.starts_with("FB")
        };
        assert!(at.iter().any(|f| f.1 == "GG"), "{at:?}");
        assert_eq!(at.iter().filter(is_text).count(), 1, "{at:?}");
        assert!(at.last().is_some_and(|f| is_text(&f)), "{at:?}");
    }
}

#[test]
fn a_console_command_goes_before_the_display() {
    let mut h = started(FakeController::charging_v9(), nova(READY, GREEN));
    h.advance(249);
    let read = rapi::ConsoleCommand::parse(b"$G3").unwrap();
    h.now = 250;
    h.console_only(read).unwrap();
    h.advance(0);
    h.pump();
    assert_eq!(received_since(&h, 250), ["G3", TAKE_OVER[1]]);
}

#[test]
fn scenario_newer_text() {
    let mut h = ready();
    let from = h.display.sent.len();
    want(&mut h, nova(["First", ""], GREEN));
    h.advance(1);
    let first = h.display.sent.len();
    assert_eq!(first, from + 1);
    for text in ["Second", "Third"] {
        want(&mut h, nova([text, ""], GREEN));
        h.advance(50);
    }
    assert_eq!(h.display.sent.len(), first, "250 ms apart");
    h.advance(3000);
    assert_eq!(h.ctl.display.text()[0], "Third           ");
    let sent = display_bodies_from(&h, first);
    assert_eq!(sent[0], "FP 0 0 Third     ");
    assert!(sent.iter().all(|b| !b.contains("Second")), "{sent:?}");
}

/// F12: the next deadline is the time of the next display command, and the pick gives none before.
#[test]
fn the_next_deadline_is_the_one_of_the_pick() {
    let mut h = started(FakeController::charging_v9(), nova(READY, GREEN));
    for frames in 1..TAKE_OVER.len() {
        let due_ms = 250 * frames as u64;
        assert_eq!(h.link.next_deadline_ms(), Some(due_ms));
        h.now = due_ms - 1;
        h.link.handle_tick(h.now);
        assert!(h.link.poll_transmit(h.now).is_none(), "{} ms", h.now);
        h.advance(1);
        assert_eq!(h.display.sent.len(), frames + 1);
    }
    // Nothing left to write but the repeat: no wake for the display.
    while h.now < 59_000 {
        let next_ms = h.link.next_deadline_ms().unwrap();
        assert!(next_ms > h.now);
        let sent = h.ctl.log.len();
        h.advance(next_ms - h.now);
        assert!(h.ctl.log.len() > sent, "woken for nothing at {next_ms}");
    }
}

// ---------------------------------------------------------------- menu and versions

#[test]
fn scenario_menu_open_on_the_controller() {
    for (state, by_status) in [(0x03, false), (0x03, true), (0x06, false), (0x06, true)] {
        let mut h = ready();
        h.display.screen = Some(changing_screen(11));
        let from = if by_status {
            h.ctl.state = state;
            h.ctl.extra_vflags = IN_MENU;
            h.advance_until(6000, |h| {
                h.link
                    .snapshot()
                    .vflags
                    .is_some_and(|v| v.value & IN_MENU != 0)
            });
            h.display.sent.len()
        } else {
            let from = h.display.sent.len();
            enter(&mut h, state, IN_MENU);
            from
        };
        h.advance(70_000);
        assert_eq!(
            display_from(&h, from),
            [],
            "state {state:#04x}, {by_status}"
        );
        assert_eq!(h.link.health(), Health::Up);
        want(&mut h, nova(READY, GREEN));
        enter(&mut h, state, 0);
        h.advance(TAKE_OVER_MS);
        let expected: &[&str] = if state == 0x06 { &["F0 1"] } else { &TAKE_OVER };
        assert_eq!(display_bodies_from(&h, from), expected);
    }
}

/// The menu closed gives the display back to the controller.
#[test]
fn scenario_display_taken_back_by_the_controller() {
    let mut h = ready();
    enter(&mut h, 0x03, IN_MENU);
    h.advance(5000);
    h.ctl.display.by_controller = true;
    h.ctl.display.draw();
    enter(&mut h, 0x03, 0);
    h.advance(TAKE_OVER_MS);
    assert_eq!(display_bodies_from(&h, TAKE_OVER.len()), TAKE_OVER);
    assert!(!h.ctl.display.by_controller);
}

fn sent_to(version: &'static str) -> Vec<String> {
    let mut ctl = FakeController::charging_v9();
    ctl.version = version;
    let mut h = started(ctl, nova(READY, GREEN));
    h.advance(130_000);
    assert_eq!(h.link.health(), Health::Up, "{version}");
    h.display.sent.iter().map(|s| s.body.clone()).collect()
}

#[test]
fn scenario_older_controller() {
    assert_eq!(sent_to("8.1.1"), ["F0 1"]);
}

#[test]
fn scenario_version_not_known() {
    for version in ["D8.2.0", "unreadable", "9", "7.1.3"] {
        assert_eq!(sent_to(version), ["F0 1"], "{version}");
    }
}

#[test]
fn displays_of_known_controllers_from_8_2_are_taken() {
    for version in ["8.2.0", "8.2.3.T2", "9.0.0", "9.0.0.core", "D9.0.0.legacy"] {
        assert_eq!(sent_to(version)[..5], TAKE_OVER, "{version}");
    }
}

// ---------------------------------------------------------------- the controller's own text

#[test]
fn the_display_is_given_back_once_per_sync() {
    let mut h = started(FakeController::charging_v9(), Screen::Controller);
    h.advance(130_000);
    assert_eq!(h.display.bodies(), ["F0 1"]);
    let boot = h.ctl.reboot(h.now, 0x03);
    h.inject(&boot);
    h.advance(130_000);
    assert_eq!(h.display.bodies(), ["F0 1", "F0 1"]);
    // Nova crashed with the display, and the option was turned off since.
    h.ctl.display.by_controller = false;
    h.restart_nova();
    h.advance(1000);
    assert_eq!(h.display.sent.len(), 3);
    assert!(h.ctl.display.by_controller);
}

#[test]
fn the_controllers_text_is_asked_for_at_any_time() {
    let mut h = ready();
    want(&mut h, Screen::Controller);
    h.advance(70_000);
    assert_eq!(display_bodies_from(&h, TAKE_OVER.len()), ["F0 1"]);
    assert!(h.ctl.display.by_controller);
    want(&mut h, nova(READY, GREEN));
    h.advance(1);
    h.advance(TAKE_OVER_MS);
    assert_eq!(display_bodies_from(&h, TAKE_OVER.len() + 1), TAKE_OVER);
}

#[test]
fn everything_is_written_again_after_a_reboot() {
    // A display command in flight as the controller restarts, or none.
    for in_flight in [false, true] {
        let mut h = ready();
        if in_flight {
            h.ctl.override_next("FB", Override::Mute);
            want(&mut h, nova(READY, 4));
            h.advance(1);
            want(&mut h, nova(READY, GREEN));
        }
        let from = h.display.sent.len();
        let boot = h.ctl.reboot(h.now, 0x03);
        h.inject(&boot);
        h.advance(TAKE_OVER_MS + 250);
        assert_eq!(display_bodies_from(&h, from), TAKE_OVER);
        assert_eq!(h.ctl.display.text()[0], READY[0]);
    }
}

// ---------------------------------------------------------------- failures

/// No warning, and still up in the same sync.
fn assert_unharmed(h: &Harness) {
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.link.snapshot().sync_generation, 1);
    let warned = |e: &LinkEvent| matches!(e, LinkEvent::CommandFailed { .. } | LinkEvent::Down);
    assert!(!h.events.iter().any(|e| warned(&e.event)));
}

/// [`ready`], then the first line changes and the controller treats the `$FP` like this. The time it
/// was sent.
fn failed_text(failure: Override) -> (Harness, u64) {
    let mut h = ready();
    h.ctl.override_next("FP", failure);
    want(&mut h, nova(["Plugged in  16 A", READY[1]], GREEN));
    let sent_ms = h.now + 1;
    h.advance(1);
    assert_eq!(display_from(&h, TAKE_OVER.len()), [(sent_ms, PLUGGED_IN)]);
    (h, sent_ms)
}

const PLUGGED_IN: &str = "FP 0 0 Plugged in";

#[test]
fn scenario_display_command_without_an_answer() {
    let (mut h, sent_ms) = failed_text(Override::Mute);
    h.advance(20_000);
    let again_ms = sent_ms + REPLY_TIMEOUT_MS + 10_000;
    let sent = display_from(&h, TAKE_OVER.len() + 1);
    assert_eq!(sent, [(again_ms, PLUGGED_IN)]);
    assert_eq!(h.ctl.display.text()[0], "Plugged in  16 A");
    assert_unharmed(&h);
}

#[test]
fn a_refusal_with_or_without_a_sequence_number_waits_10_s() {
    for refusal in [Override::Nk(""), Override::BareNak] {
        let (mut h, sent_ms) = failed_text(refusal);
        h.advance(20_000);
        let sent = display_from(&h, TAKE_OVER.len() + 1);
        assert_eq!(sent, [(sent_ms + 10_000, PLUGGED_IN)]);
        assert_unharmed(&h);
    }
}

#[test]
fn a_colour_without_an_answer_is_sent_again() {
    let mut h = ready();
    h.ctl.override_next("FB", Override::Mute);
    want(&mut h, nova(READY, 4));
    let sent_ms = h.now + 1;
    h.advance(1);
    h.advance(20_000);
    let again_ms = sent_ms + REPLY_TIMEOUT_MS + 10_000;
    let sent = display_from(&h, TAKE_OVER.len());
    assert_eq!(sent, [(sent_ms, "FB 4"), (again_ms, "FB 4")]);
    assert_eq!(h.ctl.display.colour, 4);
}

/// Without an answer Nova may not write the display: no text goes before another `$F0 0`.
#[test]
fn a_take_over_without_an_answer_starts_again() {
    let mut ctl = FakeController::charging_v9();
    ctl.override_next("F0", Override::Mute);
    let mut h = started(ctl, nova(READY, GREEN));
    let again_ms = REPLY_TIMEOUT_MS + 10_000;
    h.advance(again_ms + TAKE_OVER_MS);
    assert_eq!(display_from(&h, 0)[..2], [(0, "F0 0"), (again_ms, "F0 0")]);
    assert_eq!(display_bodies_from(&h, 1), TAKE_OVER);
}

/// The answer that comes after its 2000 ms proves nothing, and closes no other command.
#[test]
fn a_late_answer_to_a_display_command_is_ignored() {
    for late in ["OK", "NK"] {
        let (mut h, sent_ms) = failed_text(Override::Mute);
        let seq = h.display.sent.last().unwrap().seq;
        h.ctl.override_next("GG", Override::Mute);
        h.advance(REPLY_TIMEOUT_MS + 100);
        assert_eq!(h.sent.last().unwrap().body, "GG", "in flight");
        h.inject(&line(&format!("{late} :{seq:02X}")));
        assert!(h.link.in_flight_sent_at_ms().is_some());
        h.advance(20_000);
        let sent = display_from(&h, TAKE_OVER.len() + 1);
        assert_eq!(sent, [(sent_ms + REPLY_TIMEOUT_MS + 10_000, PLUGGED_IN)]);
        assert_eq!(h.link.health(), Health::Up);
    }
}

#[test]
fn scenario_controller_without_a_display() {
    let run = |display: bool| {
        let mut ctl = FakeController::charging_v9();
        ctl.absent.extend(["FP", "FB"]);
        let mut h = Harness::new(LinkConfig::default(), ctl);
        h.core = Some(RUN_16);
        h.display.screen = display.then(|| changing_screen(9));
        h.start();
        h.advance(300_000);
        h
    };
    let (with, without) = (run(true), run(false));
    let refused: Vec<u64> = with
        .display
        .sent
        .iter()
        .filter(|s| !s.body.starts_with("F0"))
        .map(|s| s.at_ms)
        .collect();
    assert!((25..=30).contains(&refused.len()), "{refused:?}");
    assert!(refused.windows(2).all(|w| w[1] - w[0] >= 10_000));
    assert_eq!(others(&with), others(&without));
    assert_unharmed(&with);
}

/// When the link is reported down, from a cut at `cut_ms`, and the frames sent in vain until then,
/// those of the display apart.
fn down_after(
    cfg: LinkConfig,
    cut_ms: u64,
    display: bool,
    cut: fn(&mut FakeController),
) -> (u64, usize) {
    let mut h = Harness::new(cfg, FakeController::charging_v9());
    h.core = Some(RUN_16);
    h.display.screen = display.then(|| changing_screen(cut_ms));
    h.start();
    h.advance(cut_ms);
    cut(&mut h.ctl);
    h.advance(30_000);
    let down = h.events.iter().find(|e| e.event == LinkEvent::Down);
    let down = down.unwrap_or_else(|| panic!("cut at {cut_ms}: never down"));
    let lost = &h.sent[..down.sent_before];
    let lost = lost.iter().filter(|s| s.at_ms > cut_ms).count();
    (down.at_ms, lost)
}

#[test]
fn scenario_dead_link() {
    for cut_ms in (1000..12_000).step_by(37) {
        let cut = |ctl: &mut FakeController| ctl.mute = true;
        let (without_ms, _) = down_after(LinkConfig::default(), cut_ms, false, cut);
        let (with_ms, lost) = down_after(LinkConfig::default(), cut_ms, true, cut);
        assert!(
            with_ms <= without_ms + REPLY_TIMEOUT_MS,
            "cut at {cut_ms}: down at {with_ms}, {without_ms} without a display"
        );
        assert_eq!(
            lost, 3,
            "cut at {cut_ms}: the failure of a display command counts"
        );
    }
}

/// A controller that answers the display commands only. The other polls are rare here: with a `$GG`
/// every second, no display command could leave between two failures.
#[test]
fn an_answer_to_a_display_command_hides_no_dead_link() {
    fn cut(ctl: &mut FakeController) {
        for name in ["GG", "GS", "GP", "GC", "GF", "SY", "SC", "SV", "GE"] {
            for _ in 0..10 {
                ctl.override_next(name, Override::Mute);
            }
        }
    }
    let rare_ms = 300_000;
    let cfg = LinkConfig {
        polls: PollPeriods {
            meter_ms: rare_ms,
            temperatures_ms: rare_ms,
            current_range_active_ms: rare_ms,
            current_range_idle_ms: rare_ms,
            ..PollPeriods::default()
        },
        ..LinkConfig::default()
    };
    for cut_ms in (1000..12_000).step_by(137) {
        let without = down_after(cfg, cut_ms, false, cut);
        let with = down_after(cfg, cut_ms, true, cut);
        assert_eq!((with, with.1), (without, 3), "cut at {cut_ms}");
    }
}

// ---------------------------------------------------------------- faults

#[test]
fn scenario_fault_after_a_failed_command() {
    // Read while the `$FP` waits for its answer, then 1 s after it failed.
    for fault_after_ms in [1000, REPLY_TIMEOUT_MS + 1000] {
        let (mut h, sent_ms) = failed_text(Override::Mute);
        h.advance(fault_after_ms);
        enter(&mut h, 0x06, 0);
        h.advance(30_000);
        let at_ms = sent_ms + fault_after_ms.max(REPLY_TIMEOUT_MS);
        assert_eq!(display_from(&h, TAKE_OVER.len() + 1), [(at_ms, "F0 1")]);
        assert!(h.ctl.display.by_controller);
    }
}

/// The 2 s are those of a `$F0 1` that failed, not of a `$F0 0`.
#[test]
fn a_fault_after_a_failed_take_over_gives_the_display_back_at_once() {
    let mut ctl = FakeController::charging_v9();
    ctl.override_next("F0", Override::Mute);
    let mut h = started(ctl, nova(READY, GREEN));
    h.advance(REPLY_TIMEOUT_MS + 100);
    let fault_ms = h.now;
    enter(&mut h, 0x06, 0);
    h.advance(30_000);
    assert_eq!(display_from(&h, 0), [(0, "F0 0"), (fault_ms, "F0 1")]);
}

#[test]
fn scenario_answer_lost_in_a_fault() {
    let mut h = ready();
    for lost in [Override::Mute, Override::ReplyLost, Override::BareNak] {
        h.ctl.override_next("F0", lost);
    }
    enter(&mut h, 0x06, 0);
    let first_ms = h.now;
    h.advance(120_000);
    let second_ms = first_ms + REPLY_TIMEOUT_MS + 2000;
    let third_ms = second_ms + REPLY_TIMEOUT_MS + 2000;
    let expected = [first_ms, second_ms, third_ms, third_ms + 2000].map(|t| (t, "F0 1"));
    assert_eq!(display_from(&h, TAKE_OVER.len()), expected);
}

#[test]
fn scenario_fault_ends() {
    let mut h = ready();
    enter(&mut h, 0x06, 0);
    h.advance(100_000);
    // Another fault is the same one for the display.
    enter(&mut h, 0x07, 0);
    h.advance(10_000);
    assert_eq!(display_bodies_from(&h, TAKE_OVER.len()), ["F0 1"]);
    enter(&mut h, 0x03, 0);
    h.advance(TAKE_OVER_MS);
    assert_eq!(display_bodies_from(&h, TAKE_OVER.len() + 1), TAKE_OVER);
    assert_eq!(h.ctl.display.text()[0], READY[0]);
}

/// The controller has its own text already: a fault asks for nothing.
#[test]
fn a_fault_with_the_controllers_text_sends_nothing() {
    let mut h = started(FakeController::charging_v9(), Screen::Controller);
    h.advance(1000);
    enter(&mut h, 0x06, 0);
    h.advance(70_000);
    enter(&mut h, 0x03, 0);
    h.advance(70_000);
    assert_eq!(h.display.bodies(), ["F0 1"]);
}

/// A `$FP` on its way as the fault starts: the controller drew its message, the text went over it.
#[test]
fn a_text_answered_after_the_fault_was_read_is_not_taken_for_shown() {
    let mut h = ready();
    h.display.delay_next_reply_ms = Some(500);
    want(&mut h, nova(["Plugged in  16 A", READY[1]], GREEN));
    h.advance(1);
    enter(&mut h, 0x06, 0);
    h.advance(1000);
    enter(&mut h, 0x03, 0);
    h.advance(3000);
    let sent = display_bodies_from(&h, TAKE_OVER.len());
    assert_eq!(sent[..3], [PLUGGED_IN, "F0 1", "F0 0"]);
    assert_eq!(h.ctl.display.text()[0], "Plugged in  16 A");
}

/// A fault read and ended while a display command waits for its answer: no `$F0 1` could leave, yet
/// the controller drew over everything.
#[test]
fn a_fault_too_short_for_an_answer_has_everything_written_again() {
    let mut h = ready();
    h.display.delay_next_reply_ms = Some(1000);
    want(&mut h, nova(READY, 4));
    h.advance(1);
    want(&mut h, nova(READY, GREEN));
    h.ctl.display.draw();
    enter(&mut h, 0x06, 0);
    h.advance(100);
    enter(&mut h, 0x03, 0);
    h.advance(1000 + TAKE_OVER_MS);
    let sent = display_bodies_from(&h, TAKE_OVER.len());
    assert_eq!((sent[0], &sent[1..]), ("FB 4", &TAKE_OVER[..]));
    assert_eq!(h.ctl.display.text()[0], READY[0]);
}
