//! The gesture on the button of the Wi-Fi board (change `m4-physical-recovery`, design D1): a
//! hold asks for a temporary access point; a longer one followed by a second, short one asks for a
//! reset. The levels and the time are given, never read.
//!
//! An edge is timed at its **first** millisecond, the first sample of the new level, for a press
//! as for a release; it is believed [`DEBOUNCE_MS`] later. Every duration and deadline runs
//! between edges timed this way.
//!
//! A failed read or a restart starts again from [`BoardButton::new`].

/// A level counts once it has lasted this long.
pub const DEBOUNCE_MS: u64 = 50;
/// A longer time between two samples cancels the gesture.
pub const MAX_GAP_MS: u64 = 500;
/// A first hold released from here on asks for the access point.
pub const ACCESS_MS: u64 = 2_000;
/// From here on it arms the reset instead.
pub const ARM_MS: u64 = 10_000;
/// From here on it does nothing.
pub const IGNORED_MS: u64 = 20_000;
/// The second hold confirms from here.
pub const CONFIRM_MIN_MS: u64 = 2_000;
/// And no longer from here.
pub const CONFIRM_MAX_MS: u64 = 5_000;
/// The second hold is released sooner than this after the arming release.
pub const ARMED_MS: u64 = 15_000;

/// What a release asks for. Not `Clone`: one gesture, one action.
#[derive(Debug, PartialEq, Eq)]
pub enum Gesture {
    Access,
    FactoryReset(ResetGesture),
}

/// The proof that the reset gesture was made on the board. Only [`BoardButton::sample`] builds
/// one, and what starts the reset takes it by move: no network route can (design D3).
#[derive(Debug, PartialEq, Eq)]
pub struct ResetGesture(());

/// What the person at the button is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Releasing asks for the access point.
    Access,
    /// Releasing arms the reset.
    Reset,
    /// The reset is armed: a second hold confirms it.
    Confirm,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    /// No stable release seen yet: at start, and after a cancellation. Counts as pressed.
    Disarmed,
    Idle,
    Held {
        since_ms: u64,
    },
    Armed {
        armed_ms: u64,
    },
    Confirming {
        armed_ms: u64,
        since_ms: u64,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct BoardButton {
    /// Holds the debounced level too.
    phase: Phase,
    last_ms: Option<u64>,
    /// The first sample of a level that is not the debounced one.
    edge_ms: Option<u64>,
}

impl Default for BoardButton {
    fn default() -> BoardButton {
        BoardButton::new()
    }
}

impl BoardButton {
    pub const fn new() -> BoardButton {
        BoardButton {
            phase: Phase::Disarmed,
            last_ms: None,
            edge_ms: None,
        }
    }

    /// Takes one sample at `now_ms`, a monotonic time. A gesture is given once, by the sample
    /// that makes its last release stable.
    pub fn sample(&mut self, now_ms: u64, pressed: bool) -> Option<Gesture> {
        if self
            .last_ms
            .is_some_and(|last| now_ms < last || now_ms - last > MAX_GAP_MS)
        {
            *self = BoardButton::new();
        }
        self.last_ms = Some(now_ms);
        let debounced = matches!(
            self.phase,
            Phase::Disarmed | Phase::Held { .. } | Phase::Confirming { .. }
        );
        if pressed == debounced {
            self.edge_ms = None;
            return None;
        }
        let edge_ms = *self.edge_ms.get_or_insert(now_ms);
        if now_ms - edge_ms < DEBOUNCE_MS {
            return None;
        }
        self.edge_ms = None;
        let mut gesture = None;
        self.phase = match self.phase {
            Phase::Disarmed => Phase::Idle,
            Phase::Idle => Phase::Held { since_ms: edge_ms },
            Phase::Held { since_ms } => match edge_ms - since_ms {
                ACCESS_MS..ARM_MS => {
                    gesture = Some(Gesture::Access);
                    Phase::Idle
                }
                ARM_MS..IGNORED_MS => Phase::Armed { armed_ms: edge_ms },
                _ => Phase::Idle,
            },
            Phase::Armed { armed_ms } if edge_ms - armed_ms < ARMED_MS => Phase::Confirming {
                armed_ms,
                since_ms: edge_ms,
            },
            // The arming expired: a new gesture.
            Phase::Armed { .. } => Phase::Held { since_ms: edge_ms },
            Phase::Confirming { armed_ms, since_ms } => {
                if (CONFIRM_MIN_MS..CONFIRM_MAX_MS).contains(&(edge_ms - since_ms))
                    && edge_ms - armed_ms < ARMED_MS
                {
                    gesture = Some(Gesture::FactoryReset(ResetGesture(())));
                }
                Phase::Idle
            }
        };
        gesture
    }

    /// The stage at the last sample; `None` before 2 s of a first hold, and once the gesture is over
    /// or can no longer act. While an edge is not yet believed, time stands still at it: the stage
    /// shown is the one it will act on.
    pub fn stage(&self) -> Option<Stage> {
        let at_ms = self.edge_ms.or(self.last_ms)?;
        match self.phase {
            Phase::Disarmed | Phase::Idle => None,
            Phase::Held { since_ms } => match at_ms - since_ms {
                ACCESS_MS..ARM_MS => Some(Stage::Access),
                ARM_MS..IGNORED_MS => Some(Stage::Reset),
                _ => None,
            },
            Phase::Armed { armed_ms } => (at_ms - armed_ms < ARMED_MS).then_some(Stage::Confirm),
            Phase::Confirming { armed_ms, since_ms } => (at_ms - since_ms < CONFIRM_MAX_MS
                && at_ms - armed_ms < ARMED_MS)
                .then_some(Stage::Confirm),
        }
    }
}
