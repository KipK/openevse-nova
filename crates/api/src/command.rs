//! What came back from a charger command, and its D4 render (spec `local-api`, "Commands map
//! one-to-one to charger commands": the mapping is the rows of `route::ENDPOINTS`). No limit, gate or
//! timing rule lives here: the charger validates and the refusal is rendered as it comes.

use evse_core::charger::{Accepted, Command, Mode as ChargerMode, Rejected};
use serde::Serialize;

use crate::error::ApiError;
use crate::render::{self, BufferFull, Reply};

/// What came back from submitting a command to the charger loop. The firmware glue builds it
/// from its bounded channel and one-shot reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The charger answered within [`crate::queue::REPLY_TIMEOUT_MS`].
    Replied(Result<Accepted, Rejected>),
    /// The command could not be queued, or a factory reset refused it: nothing was applied (503
    /// `busy`). The glue must queue with a non-blocking `try_send` (a handler that waits for
    /// room would hold its connection and could outlive the deadline);
    /// [`crate::queue::Slots::submit`] returning `None` is the same case, and so is
    /// [`crate::queue::Pending::finish`] for a command the factory-reset latch refused.
    QueueFull,
    /// Queued and withdrawn at the deadline ([`crate::queue::Pending::finish`]): the charger
    /// never applies it, but the client cannot know what else changed meanwhile.
    NoReply,
}

/// A stop, `Pause` or mode Off: other commands never make one refused as busy
/// (`m3-mqtt-discovery` D4, INV3).
pub(crate) fn is_stop(command: Command) -> bool {
    matches!(command, Command::Pause | Command::SetMode(ChargerMode::Off))
}

impl Outcome {
    pub fn into_result(self) -> Result<Accepted, ApiError> {
        match self {
            Outcome::Replied(r) => r.map_err(ApiError::from),
            Outcome::QueueFull => Err(ApiError::Busy),
            Outcome::NoReply => Err(ApiError::OutcomeUnknown),
        }
    }
}

#[derive(Serialize)]
struct CommandAccepted {
    settings_rev: u32,
}

/// 200 `{settings_rev}` or the D4 error of the outcome.
pub fn render_outcome(outcome: Outcome, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    match outcome.into_result() {
        Ok(a) => render::json(
            200,
            &CommandAccepted {
                settings_rev: a.settings_rev,
            },
            buf,
        ),
        Err(e) => render::error(e, buf),
    }
}
