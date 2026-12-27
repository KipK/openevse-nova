//! Who decides, as it must be (change `m2-schedule-boost`, D1, D6b, D7), worked out apart from the
//! core's decision and compared with what the core publishes: a solar cap where the sun decides, the
//! schedule gate where nothing does, neither where the rules of mode Normal do.
//!
//! It shares four things with the core, tested elsewhere: `in_force` (`schedule`), the mode in
//! force, the debounced presence of the vehicle, and the goal reached, which must be that of the
//! harness's own counters to 1 Wh.
use evse_core::charger::{Charger, Mode, PLAUSIBLE_UNIX_S};
use evse_core::constraints::{CapSource, Gate};
use evse_core::schedule::{in_force, in_slot, local_time, Schedule};

/// What the clock decides must show within this time (spec `charge-schedule`).
const EDGE_MS: u64 = 2_000;
/// A start in progress keeps who decides for this long at most (D6b).
const START_MAX_MS: u64 = 15_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decides {
    Normal,
    Sun,
    Nothing,
}

/// What the property tests count.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    /// Turns in which only a start in progress kept who decides.
    pub held_by_a_start: usize,
    /// The clock, the goal or the end of a Boost took a charge from the rules of mode Normal.
    pub to_sun: usize,
    pub to_nothing: usize,
    pub goal_reached: usize,
    /// Turns in which the random delay of a start held mode Scheduled back.
    pub held_by_a_delay: usize,
    /// Boosts ended by their time, by an unplug, by a pause.
    pub boost_timed_out: usize,
    pub boost_unplugged: usize,
    pub boost_paused: usize,
    /// A resume was cut without an answer to its `$FE`: an external stop is back.
    pub stop_back: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Oracle {
    mode: Mode,
    /// Its end, `u64::MAX` without a time.
    boost: Option<u64>,
    presence: Option<bool>,
    shown: Option<Decides>,
    /// The core and the oracle have disagreed since then.
    since_ms: Option<u64>,
    /// The first `$FE` or `$SB` of a start whose outcome was not read.
    start_ms: Option<u64>,
    /// That start sent a `$FE`, and none got a final answer.
    unanswered: bool,
    /// The latest resume was accepted while only that start kept who decides.
    outlives_start: bool,
    goal_reached: bool,
    pub seen: Seen,
}

/// What the harness handed in, now.
#[derive(Clone, Copy)]
pub struct Given<'a> {
    pub now_ms: u64,
    pub unix_s: Option<u64>,
    pub schedule: &'a Schedule,
    /// The charger's `schedule_seed`.
    pub seed: u32,
    pub solar_enabled: bool,
    /// Energy of the session, Wh.
    pub session_wh: Option<i128>,
}

pub fn shown(ch: &Charger, now_ms: u64) -> Decides {
    let state = ch.state(now_ms);
    let sun = state
        .caps
        .iter()
        .any(|c| c.source == CapSource::Solar && c.state.value_ma().is_some());
    match (sun, state.closed.contains(Gate::Schedule)) {
        (true, false) => Decides::Sun,
        (false, true) => Decides::Nothing,
        (false, false) => Decides::Normal,
        (true, true) => panic!("at {now_ms}: the sun and the schedule both decide"),
    }
}

/// `a` charges in fewer cases than `b`.
fn less(a: Decides, b: Decides) -> bool {
    matches!(
        (a, b),
        (Decides::Sun | Decides::Nothing, Decides::Normal) | (Decides::Nothing, Decides::Sun)
    )
}

impl Oracle {
    pub fn new(mode: Mode) -> Oracle {
        Oracle {
            mode,
            boost: None,
            presence: None,
            shown: None,
            since_ms: None,
            start_ms: None,
            unanswered: false,
            outlives_start: false,
            goal_reached: false,
            seen: Seen::default(),
        }
    }

    /// A new run of Nova: no Boost.
    pub fn restart(&mut self, mode: Mode) {
        *self = Oracle {
            seen: self.seen,
            ..Oracle::new(mode)
        };
    }

    pub fn boost(&mut self, now_ms: u64, duration_s: Option<u32>) {
        self.boost =
            Some(duration_s.map_or(u64::MAX, |s| now_ms.saturating_add(u64::from(s) * 1_000)));
    }

    pub fn stop_boost(&mut self) {
        self.boost = None;
    }

    pub fn paused(&mut self) {
        self.seen.boost_paused += usize::from(self.boost.take().is_some());
        self.start_ended();
    }

    /// `answered`: a `$FE` got its final answer, or woke the controller; `None` for a `$SB`.
    pub fn start_sent(&mut self, now_ms: u64, answered: Option<bool>) {
        self.start_ms.get_or_insert(now_ms);
        if let Some(answered) = answered {
            self.unanswered = !answered;
        }
    }

    pub fn start_ended(&mut self) {
        self.start_ms = None;
        self.unanswered = false;
    }

    pub fn start_in_progress(&self) -> bool {
        self.start_ms.is_some()
    }

    pub fn start_unanswered(&self) -> bool {
        self.unanswered
    }

    /// What allowed a start without an answer is gone since the last look, and the resume behind it
    /// too (D6b): not by the user who chose a mode where the sun decides, and not a resume made
    /// after that.
    pub fn cancels_the_start(&self, ch: &Charger, now_ms: u64) -> bool {
        let now = shown(ch, now_ms);
        let sun_chosen = ch.settings().mode != self.mode && now == Decides::Sun;
        let gone = self.shown.is_some_and(|was| less(now, was)) && !sun_chosen;
        gone && self.unanswered && !self.outlives_start
    }

    /// Before the core hears of a resume: only a start in progress keeps who decides.
    pub fn only_a_start_keeps(&self, given: Given) -> bool {
        let boost = self.boost.filter(|until| given.now_ms < *until);
        let expected = Oracle { boost, ..*self }.expected(given, self.goal_reached);
        let starting = self
            .start_ms
            .is_some_and(|at| given.now_ms - at < START_MAX_MS);
        starting && self.shown.is_some_and(|was| less(expected, was))
    }

    /// An accepted resume, by a command, the button, a Boost or the end of mode Off.
    pub fn resumed(&mut self, outlives_start: bool) {
        self.outlives_start = outlives_start;
    }

    /// The table of D1. `goal_reached` is given: the counters of the core round.
    fn expected(&self, given: Given, goal_reached: bool) -> Decides {
        let s = given.schedule;
        let slots = !s.slots.as_slice().is_empty();
        let zone = s.zone.filter(|_| s.enabled && slots);
        match self.mode {
            Mode::Normal | Mode::Off => Decides::Normal,
            Mode::Solar | Mode::Scheduled if self.boost.is_some() => Decides::Normal,
            Mode::Solar => Decides::Sun,
            Mode::Scheduled => {
                let Some(zone) = zone else {
                    return Decides::Nothing;
                };
                let unix_s = given.unix_s.filter(|s| *s >= PLAUSIBLE_UNIX_S);
                let inside = unix_s
                    .is_some_and(|t| in_force(t, &zone, &s.slots, s.random_start_min, given.seed));
                if inside && !goal_reached {
                    Decides::Normal
                } else if s.sun_outside && given.solar_enabled {
                    Decides::Sun
                } else {
                    Decides::Nothing
                }
            }
        }
    }

    /// In a slot of mode Scheduled, held back by the random delay of its start.
    fn delayed(&self, given: Given) -> bool {
        let s = given.schedule;
        let unix_s = given.unix_s.filter(|s| *s >= PLAUSIBLE_UNIX_S);
        let (Some(t), Some(zone)) = (unix_s, s.zone) else {
            return false;
        };
        self.mode == Mode::Scheduled
            && self.boost.is_none()
            && s.enabled
            && in_slot(local_time(t, &zone), &s.slots)
            && !in_force(t, &zone, &s.slots, s.random_start_min, given.seed)
    }

    /// The goal by the published status, which must be the one of the counters to 1 Wh.
    fn follow_goal(&mut self, ch: &Charger, given: Given) {
        let s = given.schedule;
        let on = s.enabled && s.zone.is_some() && !s.slots.as_slice().is_empty();
        let reached = ch.schedule_status().goal_reached;
        let over = s
            .goal_wh
            .filter(|_| on)
            .zip(given.session_wh)
            .map(|(goal, wh)| wh - i128::from(goal));
        match over {
            Some(-1..=1) => {}
            Some(over) => assert_eq!(reached, over > 0, "{over} Wh at {}", given.now_ms),
            None => assert!(!reached, "no goal or no session at {}", given.now_ms),
        }
        self.seen.goal_reached += usize::from(reached && !self.goal_reached);
        self.goal_reached = reached;
    }

    /// After every call into the charger and its events.
    pub fn follow(&mut self, ch: &Charger, given: Given) {
        let now = given.now_ms;
        let mode = ch.settings().mode;
        let chosen = std::mem::replace(&mut self.mode, mode) != mode;
        if chosen {
            self.boost = None;
        }
        let presence = ch.state(now).energy.presence;
        if std::mem::replace(&mut self.presence, presence) == Some(true) && presence == Some(false)
        {
            self.seen.boost_unplugged += usize::from(self.boost.take().is_some());
        }
        if self.boost.is_some_and(|until| now >= until) {
            self.boost = None;
            self.seen.boost_timed_out += 1;
        }
        // INV7. The core ends a Boost by its time in its next turn.
        let boost = ch.boost().map(|b| b.until_ms.unwrap_or(u64::MAX));
        assert_eq!(boost.filter(|until| now < *until), self.boost, "at {now}");
        self.follow_goal(ch, given);
        self.seen.held_by_a_delay += usize::from(self.delayed(given));

        let shown = shown(ch, now);
        let expected = self.expected(given, self.goal_reached);
        let was = self.shown.replace(shown);
        if was == Some(Decides::Normal) && !chosen {
            self.seen.to_sun += usize::from(shown == Decides::Sun);
            self.seen.to_nothing += usize::from(shown == Decides::Nothing);
        }
        if shown == expected {
            self.since_ms = None;
            return;
        }
        // INV12: a start only keeps what was, and not for long.
        let since_ms = *self.since_ms.get_or_insert(now);
        let starting = self
            .start_ms
            .is_some_and(|at| now - at < START_MAX_MS + EDGE_MS);
        let what = format!("{shown:?} for {expected:?} at {now} since {since_ms}, was {was:?}");
        assert!(
            shown != Decides::Normal || was == Some(Decides::Normal),
            "{what}"
        );
        if less(expected, shown) && starting {
            assert_eq!(was, Some(shown), "{what}");
            assert!(!(chosen && expected == Decides::Sun), "{what}");
            self.seen.held_by_a_start += 1;
            // Once the start is over, the core has the time of an edge.
            self.since_ms = None;
        } else {
            assert!(!chosen && now - since_ms < EDGE_MS, "{what}");
        }
    }
}
