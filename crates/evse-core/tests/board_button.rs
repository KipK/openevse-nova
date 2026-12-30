//! The gesture of the board button (change `m4-physical-recovery`, design D1), L1: the scenarios
//! of `physical-recovery`, each threshold on both sides, and invariant I1.
use evse_core::board_button::{BoardButton, Gesture, Stage};
use proptest::prelude::*;

/// A gesture as the tests compare it: they cannot build a `ResetGesture`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Given {
    Access,
    Reset,
}

fn given(gesture: Gesture) -> Given {
    match gesture {
        Gesture::Access => Given::Access,
        Gesture::FactoryReset(_) => Given::Reset,
    }
}

/// The period of the firmware's task.
const PERIOD_MS: u64 = 20;

/// A button that has been seen released, sampled every 20 ms and at each change of level: a run
/// lasts exactly the time between its two edges.
struct Rig {
    button: BoardButton,
    now_ms: u64,
}

impl Rig {
    fn new() -> Rig {
        let mut rig = Rig {
            button: BoardButton::new(),
            now_ms: 0,
        };
        assert_eq!(rig.up(100), []);
        rig
    }

    fn run(&mut self, pressed: bool, ms: u64) -> Vec<Given> {
        let end = self.now_ms + ms;
        let mut all = Vec::new();
        while self.now_ms < end {
            all.extend(self.button.sample(self.now_ms, pressed).map(given));
            self.now_ms = end.min(self.now_ms + PERIOD_MS);
        }
        all
    }

    fn down(&mut self, ms: u64) -> Vec<Given> {
        self.run(true, ms)
    }

    fn up(&mut self, ms: u64) -> Vec<Given> {
        self.run(false, ms)
    }

    /// Holds for `ms`, then releases long enough for the release to count.
    fn hold(&mut self, ms: u64) -> Vec<Given> {
        let mut all = self.down(ms);
        all.extend(self.up(100));
        all
    }

    /// Arms the reset; the clock is then `since_ms` after the arming release.
    fn armed(since_ms: u64) -> Rig {
        let mut rig = Rig::new();
        assert_eq!(rig.down(10_000), []);
        assert_eq!(rig.up(since_ms), []);
        rig
    }

    fn stage(&self) -> Option<Stage> {
        self.button.stage()
    }
}

#[test]
fn scenario_held_at_startup() {
    let mut rig = Rig {
        button: BoardButton::new(),
        now_ms: 0,
    };
    assert_eq!(rig.down(12_000), []);
    assert_eq!(rig.stage(), None);
    assert_eq!(rig.up(1_000), []);
    assert_eq!(rig.stage(), None);
    // Armed by nothing: a second hold is a first one.
    assert_eq!(rig.hold(3_000), [Given::Access]);
}

#[test]
fn scenario_access_at_the_lower_boundary() {
    let mut rig = Rig::new();
    assert_eq!(rig.hold(1_999), []);
    assert_eq!(rig.hold(2_000), [Given::Access]);
}

#[test]
fn the_bounds_of_the_first_hold() {
    for (ms, access, armed) in [
        (9_999, true, false),
        (10_000, false, true),
        (19_999, false, true),
        (20_000, false, false),
        (600_000, false, false),
    ] {
        let mut rig = Rig::new();
        let expected: &[Given] = if access { &[Given::Access] } else { &[] };
        assert_eq!(rig.hold(ms), expected, "{ms}");
        assert_eq!(rig.stage(), armed.then_some(Stage::Confirm), "{ms}");
    }
}

#[test]
fn scenario_no_action_on_crossing_a_threshold() {
    let mut rig = Rig::new();
    assert_eq!(rig.down(10_000), []);
    assert_eq!(rig.up(5_920), []);
    assert_eq!(rig.down(2_080), []);
    // Released 8 s after arming.
    assert_eq!(rig.up(100), [Given::Reset]);
    assert_eq!(rig.stage(), None);
}

#[test]
fn the_bounds_of_the_second_hold() {
    for (ms, reset) in [(1_999, false), (2_000, true), (4_999, true), (5_000, false)] {
        let mut rig = Rig::armed(1_000);
        let expected: &[Given] = if reset { &[Given::Reset] } else { &[] };
        assert_eq!(rig.hold(ms), expected, "{ms}");
        // Any second press ends the arming.
        assert_eq!(rig.stage(), None, "{ms}");
        assert_eq!(rig.hold(3_000), [Given::Access], "{ms}");
    }
}

/// Spec "Stuck or late", the second release at and before 15 s from arming.
#[test]
fn the_end_of_the_arming() {
    for (release_at_ms, reset) in [(14_999, true), (15_000, false)] {
        let mut rig = Rig::armed(release_at_ms - 3_000);
        let expected: &[Given] = if reset { &[Given::Reset] } else { &[] };
        assert_eq!(rig.hold(3_000), expected, "{release_at_ms}");
    }
}

/// A press that spans the expiry is consumed; one that starts at it is a new gesture.
#[test]
fn a_press_at_the_expiry() {
    let mut rig = Rig::armed(14_999);
    assert_eq!(rig.down(1_000), []);
    assert_eq!(rig.stage(), None);
    assert_eq!(rig.down(10_000), []);
    assert_eq!(rig.up(100), []);
    assert_eq!(rig.stage(), None);

    // Pressed 15 s after arming: the first hold of a new gesture.
    let mut rig = Rig::armed(15_000);
    assert_eq!(rig.hold(3_000), [Given::Access]);
}

#[test]
fn the_stages() {
    let mut rig = Rig::new();
    // A step samples at its first millisecond: the last sample is 20 ms before the clock.
    for (ms, stage) in [
        (2_000, None),
        (20, Some(Stage::Access)),
        (7_980, Some(Stage::Access)),
        (20, Some(Stage::Reset)),
        (9_980, Some(Stage::Reset)),
        (20, None),
    ] {
        rig.down(ms);
        assert_eq!(rig.stage(), stage, "{}", rig.now_ms);
    }
    let mut rig = Rig::armed(100);
    assert_eq!(rig.stage(), Some(Stage::Confirm));
    rig.down(5_000);
    assert_eq!(rig.stage(), Some(Stage::Confirm));
    rig.down(20);
    assert_eq!(rig.stage(), None);
    // The arming runs out with nobody there.
    let mut rig = Rig::armed(15_000);
    assert_eq!(rig.stage(), Some(Stage::Confirm));
    rig.up(20);
    assert_eq!(rig.stage(), None);
}

/// While a release is not yet believed, the stage is the one that it will act on.
#[test]
fn the_stage_holds_still_during_a_release() {
    let mut rig = Rig::new();
    rig.down(9_990);
    assert_eq!(rig.up(40), []);
    assert_eq!(rig.stage(), Some(Stage::Access));
    assert_eq!(rig.up(40), [Given::Access]);
}

#[test]
fn a_change_counts_after_50_ms() {
    // A release that ends 49 ms after its edge does not split a hold.
    let mut rig = Rig::new();
    rig.down(1_000);
    rig.up(49);
    assert_eq!(rig.down(1_000), []);
    assert_eq!(rig.up(100), [Given::Access]);
    // A longer one does.
    let mut rig = Rig::new();
    rig.down(1_000);
    // Long enough to be sampled 60 ms after its edge.
    rig.up(61);
    assert_eq!(rig.down(1_000), []);
    assert_eq!(rig.up(100), []);
    // The sample 50 ms after the edge believes it.
    let mut rig = Rig::new();
    rig.down(3_000);
    let edge_ms = rig.now_ms;
    assert_eq!(rig.button.sample(edge_ms, false), None);
    assert_eq!(rig.button.sample(edge_ms + 49, false), None);
    assert_eq!(
        rig.button.sample(edge_ms + 50, false),
        Some(Gesture::Access)
    );
}

#[test]
fn a_gap_of_500_ms_is_accepted_and_501_cancels() {
    for (gap_ms, kept) in [(500, true), (501, false)] {
        let mut rig = Rig::new();
        rig.down(3_000);
        // The last sample was 20 ms before the clock.
        rig.now_ms += gap_ms - PERIOD_MS;
        rig.down(100);
        let expected: &[Given] = if kept { &[Given::Access] } else { &[] };
        assert_eq!(rig.up(100), expected, "{gap_ms}");
    }
}

#[test]
fn scenario_bounce_or_sampling_interrupted() {
    let mut rig = Rig::new();
    rig.down(1_500);
    rig.up(40);
    rig.down(1_500);
    assert_eq!(rig.stage(), Some(Stage::Access));
    rig.now_ms += 501;
    assert_eq!(rig.down(3_000), []);
    assert_eq!(rig.stage(), None);
    assert_eq!(rig.up(100), []);
    // A new stable release was enough to start again.
    assert_eq!(rig.hold(2_000), [Given::Access]);
}

#[test]
fn a_time_that_goes_back_cancels() {
    let mut rig = Rig::armed(1_000);
    rig.down(3_000);
    rig.now_ms -= 100;
    assert_eq!(rig.down(100), []);
    assert_eq!(rig.stage(), None);
    assert_eq!(rig.up(100), []);
}

/// The actions of a trace, read as a whole and not sample by sample: the oracle of the property.
fn expected(trace: &[(u64, bool)]) -> Vec<(usize, Given)> {
    let mut all = Vec::new();
    let broken = |i: usize| {
        let (before, now) = (trace[i - 1].0, trace[i].0);
        now < before || now - before > 500
    };
    let mut start = 0;
    for end in 1..=trace.len() {
        if end < trace.len() && !broken(end) {
            continue;
        }
        // The stable edges: (time of the first sample, index that believes it, level).
        let mut edges: Vec<(u64, usize, bool)> = Vec::new();
        let mut first = start;
        for i in start..end {
            if trace[i].1 != trace[first].1 {
                first = i;
            }
            let (at, level) = trace[first];
            let new = edges.last().map_or(!level, |&(_, _, last)| last != level);
            if new && trace[i].0 - at >= 50 {
                edges.push((at, i, level));
            }
        }
        // The first edge is a release; then press and release in turn.
        let mut armed = None;
        for pair in edges.get(1..).unwrap_or_default().as_chunks::<2>().0 {
            let (press, (release, index, _)) = (pair[0].0, pair[1]);
            let held = release - press;
            match armed.take().filter(|at| press - at < 15_000) {
                Some(at) => {
                    if (2_000..5_000).contains(&held) && release - at < 15_000 {
                        all.push((index, Given::Reset));
                    }
                }
                None if (2_000..10_000).contains(&held) => all.push((index, Given::Access)),
                None if (10_000..20_000).contains(&held) => armed = Some(release),
                None => {}
            }
        }
        start = end;
    }
    all
}

/// A level held for a while, sampled at some period; before it, sometimes a break in the time.
fn any_run() -> impl Strategy<Value = (bool, u64, u64, i64)> {
    let length = prop_oneof![
        2 => 0..120u64,
        3 => 1_900..5_100u64,
        2 => 9_900..15_100u64,
        1 => 19_900..20_100u64,
    ];
    let period = prop_oneof![4 => Just(20u64), 2 => 1..=500u64, 1 => Just(500u64)];
    let jump = prop_oneof![30 => Just(0i64), 1 => 481..600i64, 1 => -2_000..-20i64];
    (any::<bool>(), length, period, jump)
}

/// The four runs of a reset gesture, each around its bounds.
fn near_a_reset() -> impl Strategy<Value = Vec<(bool, u64, u64, i64)>> {
    let period = prop_oneof![4 => Just(20u64), 1 => 1..=500u64];
    let hold = prop_oneof![3 => 9_900..20_100u64, 1 => 9_900..10_100u64];
    let pause = prop_oneof![3 => 40..9_000u64, 1 => 9_000..15_100u64];
    (hold, pause, 1_900..5_100u64, 40..200u64, period).prop_map(
        |(hold, pause, confirm, end, period)| {
            vec![
                (true, hold, period, 0),
                (false, pause, period, 0),
                (true, confirm, period, 0),
                (false, end, period, 0),
            ]
        },
    )
}

proptest! {
    /// I1: one gesture gives at most one action, on any trace of levels and times; and a reset only
    /// from the stage that announces it.
    #[test]
    fn i1_one_gesture_one_action(blocks in prop::collection::vec(
        prop_oneof![3 => any_run().prop_map(|run| vec![run]), 1 => near_a_reset()],
        1..24,
    )) {
        let mut trace = Vec::new();
        let mut now = 10_000u64;
        for (pressed, length, period, jump) in blocks.into_iter().flatten() {
            now = now.saturating_add_signed(jump);
            let end = now + length;
            while now < end {
                trace.push((now, pressed));
                now = end.min(now + period);
            }
        }
        let mut button = BoardButton::new();
        let mut all = Vec::new();
        for (i, &(at, pressed)) in trace.iter().enumerate() {
            let stage = button.stage();
            if let Some(gesture) = button.sample(at, pressed).map(given) {
                let announced = match gesture {
                    Given::Access => Stage::Access,
                    Given::Reset => Stage::Confirm,
                };
                prop_assert_eq!(stage, Some(announced));
                all.push((i, gesture));
            }
        }
        prop_assert_eq!(all, expected(&trace));
    }
}
