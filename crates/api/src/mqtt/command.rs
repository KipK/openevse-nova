//! Commands received under `<base>/set/`: their admission and their refusals (change
//! `m3-mqtt-discovery`, design D4, spec `mqtt-control`).
//!
//! [`Commands::admit`] is the only way to an [`Admitted`] command, and [`Admitted::into_parts`] the
//! only way to what the MQTT task gives to the command path. What a value may be is not decided
//! here: the charger answers as it does over HTTP, and [`Refusal::write`] says it with the same
//! codes and members.
//!
//! Order of the caller, for each message received:
//! 1. [`Commands::admit`], then the command path at once: the stored revision is read by the
//!    admission, so no `.await` may come between the two (INV6);
//! 2. [`Commands::answered`] with the outcome; `true` frees the setting topics
//!    ([`super::publish::Scheduler::free_settings`]).
//!
//! [`Commands::next_refusal`] is asked when the task may publish. [`Commands`] outlives the
//! sessions, so that a reconnection does not start the rate counts again (INV3).
//!
//! Cancellation: a session that ends between 1 and 2 drops the wait, and with it the command if it
//! was not run yet; only its place in the rate count stays taken, for one second.

use core::fmt::{self, Write};

use evse_core::charger::{Command, LimitValue, Mode};
use evse_core::measurement::RangeUnit;

use super::dispatch::ReadingCells;
use crate::command::{is_stop, Outcome};
use crate::render::write_reason;
use crate::state::mode_name;

/// The topic of the refusals, under the base topic. Not retained.
pub const REFUSED_SUFFIX: &str = "command_refused";
/// The one subscription of the commands, under the base topic.
pub const FILTER_SUFFIX: &str = "set/+";
/// A payload longer than this is refused, whitespace included.
pub const PAYLOAD_MAX: usize = 32;
/// Stops, and as many other commands, admitted in any [`WINDOW_MS`].
pub const PER_WINDOW: usize = 4;
pub const WINDOW_MS: u64 = 1_000;

/// What the payload of a command topic holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accepts {
    /// `PRESS`, for this command.
    Press(Command),
    /// `ON` to resume, `OFF` to pause: the switch of the charge.
    ChargeEnabled,
    /// The code of a mode.
    Mode,
    /// The permanent limit, mA.
    CurrentLimitMa,
    /// A current in mA, one space, a duration in s; `0` clears the limit.
    TemporaryLimit,
    /// The duration of a Boost, s; `0` stops it.
    BoostS,
    /// An energy limit of the session, Wh; `0` clears a limit of this kind.
    SessionLimitWh,
    /// A time limit of the session, s; `0` clears a limit of this kind.
    SessionLimitS,
    /// A limit in state of charge, %; `0` clears a limit of this kind.
    SessionLimitSocPct,
    /// A limit in range, in the unit chosen for it; `0` clears a limit of this kind, in either unit.
    SessionLimitRange,
}

/// One row of the command table (`api/mqtt.md`, "Commands", is compared with it).
#[derive(Debug)]
pub struct CommandRow {
    /// The name after `<base>/set/`, and the `command` of a refusal.
    pub suffix: &'static str,
    pub accepts: Accepts,
}

const fn row(suffix: &'static str, accepts: Accepts) -> CommandRow {
    CommandRow { suffix, accepts }
}

/// Every command MQTT can give. Anything else under `<base>/set/` is an unknown topic.
pub static COMMANDS: [CommandRow; 12] = [
    row("mode", Accepts::Mode),
    row("current_limit_ma", Accepts::CurrentLimitMa),
    row("temporary_limit", Accepts::TemporaryLimit),
    row("boost_s", Accepts::BoostS),
    row(flash!("session_limit_wh"), Accepts::SessionLimitWh),
    row("session_limit_s", Accepts::SessionLimitS),
    row("session_limit_soc_pct", Accepts::SessionLimitSocPct),
    row("session_limit_range", Accepts::SessionLimitRange),
    row("charge_enabled", Accepts::ChargeEnabled),
    row("boost", Accepts::Press(Command::Boost { duration_s: None })),
    row("stop_boost", Accepts::Press(Command::StopBoost)),
    row(
        "clear_session_limit",
        Accepts::Press(Command::ClearSessionLimit),
    ),
];

/// One message as the client library gives it.
#[derive(Clone, Copy, Debug)]
pub struct Message<'a> {
    pub topic: &'a str,
    pub payload: &'a [u8],
    pub retained: bool,
}

/// What a message comes to.
#[derive(Debug)]
#[must_use]
pub enum Admission {
    /// Not a command topic: for [`super::dispatch::dispatch`], which counts an unknown one.
    NotACommand,
    /// Nothing to submit: dropped, refused (see [`Commands::next_refusal`]), or a `0` with nothing
    /// to remove.
    Settled,
    /// To submit before any `.await`.
    Submit(Admitted),
}

/// A command that passed the admission. Only [`Commands::admit`] makes one, and it is used once.
#[derive(Debug)]
#[must_use]
pub struct Admitted {
    command: Command,
    sent: Sent,
}

impl Admitted {
    /// The command for the command path, and what [`Commands::answered`] takes with its outcome.
    pub fn into_parts(self) -> (Command, Sent) {
        (self.command, self.sent)
    }
}

/// A command given to the command path, until its outcome.
#[derive(Debug)]
#[must_use]
pub struct Sent {
    row: &'static CommandRow,
    stop: bool,
}

/// A refused command, to publish on [`REFUSED_SUFFIX`].
#[derive(Clone, Copy, Debug)]
pub struct Refusal {
    row: &'static CommandRow,
    /// What the command path answered, never an accepted command; `None` for a payload that is not
    /// one of the topic. The error of the HTTP API is made from it only in [`Refusal::write`]: it is
    /// larger, and this is kept in static RAM.
    outcome: Option<Outcome>,
}

impl Refusal {
    /// The JSON payload. An error is one of `w`: the buffer is too small.
    pub fn write(&self, w: &mut dyn Write) -> fmt::Result {
        w.write_str("{\"event_type\":\"refused\",\"command\":\"")?;
        w.write_str(self.row.suffix)?;
        w.write_str("\",\"reason\":")?;
        match self.outcome.map(Outcome::into_result) {
            Some(Err(e)) => write_reason(e, w),
            _ => w.write_str("\"invalid_payload\"}"),
        }
    }
}

/// A place in a rate count: when it is free again.
///
/// 64 bits on purpose: in 32, a time comes round after 49.7 days and a stop could be refused by
/// mistake.
#[derive(Clone, Copy, Debug)]
struct Place {
    free_at_ms: u64,
}

impl Place {
    const FREE: Place = Place { free_at_ms: 0 };

    /// Takes the place for [`WINDOW_MS`], if it is free.
    fn take(&mut self, now_ms: u64) -> bool {
        let free = self.free_at_ms <= now_ms;
        if free {
            self.free_at_ms = now_ms.saturating_add(WINDOW_MS);
        }
        free
    }
}

/// The refusals of one kind of command: the last one not published yet, and the one place of its
/// rate.
#[derive(Clone, Copy, Debug)]
struct Report {
    refusal: Option<Refusal>,
    place: Place,
}

impl Report {
    const EMPTY: Report = Report {
        refusal: None,
        place: Place::FREE,
    };
}

/// The admission of the commands. Owner: the MQTT task, for its whole life.
///
/// A stop, a pause or mode `off`, has its own rate count and its own report: no number of other
/// commands makes one refused, or hides that one was.
#[derive(Debug)]
pub struct Commands {
    /// Of the session that runs: the settings revision it started under, and its option.
    rev: u32,
    accept: bool,
    stops: [Place; PER_WINDOW],
    others: [Place; PER_WINDOW],
    stop_report: Report,
    other_report: Report,
    /// The last message published, as far as [`Commands::next_refusal`] knows, was a refusal.
    refusal_went_last: bool,
}

impl Default for Commands {
    fn default() -> Self {
        Self::new()
    }
}

impl Commands {
    /// Accepts nothing before [`Commands::start_session`].
    pub const fn new() -> Self {
        Commands {
            rev: 0,
            accept: false,
            stops: [Place::FREE; PER_WINDOW],
            others: [Place::FREE; PER_WINDOW],
            stop_report: Report::EMPTY,
            other_report: Report::EMPTY,
            refusal_went_last: false,
        }
    }

    /// A session starts under the settings revision `rev`, read before the settings, whose option
    /// "accept commands" is `accept`. A refusal of an earlier session is not published any more.
    pub fn start_session(&mut self, rev: u32, accept: bool) {
        self.rev = rev;
        self.accept = accept;
        self.stop_report.refusal = None;
        self.other_report.refusal = None;
    }

    /// Whether `msg`, received at `now_ms`, is a command to submit. `cells` holds the stored
    /// revision and the counters. `limit` is the kind of session limit in the latest snapshot; one
    /// that changed since can at worst make `0` remove a limit set in the same instant.
    pub fn admit(
        &mut self,
        cells: &ReadingCells,
        base_topic: &str,
        msg: &Message<'_>,
        limit: Option<LimitValue>,
        now_ms: u64,
    ) -> Admission {
        let Some(row) = row_of(base_topic, msg.topic).filter(|_| self.accept) else {
            return Admission::NotACommand;
        };
        // INV2, whatever the option "use retained values".
        if msg.retained {
            cells.count_retained_dropped();
            return Admission::Settled;
        }
        // INV6: settings were stored since the session started, the option may be off.
        let Some(range_unit) = cells.range_unit_under(self.rev) else {
            return Admission::Settled;
        };
        let command = match parse(row.accepts, msg.payload, limit, range_unit) {
            Ok(Some(command)) => command,
            Ok(None) => return Admission::Settled,
            // Not a stop, even on the topic of one: what it asked is not known, and it must not
            // hide the refusal of a stop.
            Err(InvalidPayload) => {
                self.refuse(Sent { row, stop: false }, None);
                return Admission::Settled;
            }
        };
        let stop = is_stop(command);
        let places = if stop {
            &mut self.stops
        } else {
            &mut self.others
        };
        let sent = Sent { row, stop };
        if !places.iter_mut().any(|place| place.take(now_ms)) {
            self.refuse(sent, Some(Outcome::QueueFull));
            return Admission::Settled;
        }
        Admission::Submit(Admitted { command, sent })
    }

    /// The outcome of a submitted command: `true` if it was accepted, else its refusal is kept for
    /// [`Commands::next_refusal`].
    #[must_use]
    pub fn answered(&mut self, sent: Sent, outcome: Outcome) -> bool {
        let accepted = outcome.into_result().is_ok();
        if !accepted {
            self.refuse(sent, Some(outcome));
        }
        accepted
    }

    fn refuse(&mut self, Sent { row, stop }: Sent, outcome: Option<Outcome>) {
        let report = if stop {
            &mut self.stop_report
        } else {
            &mut self.other_report
        };
        report.refusal = Some(Refusal { row, outcome });
    }

    /// The refusal to publish now, that of a stop first: at most one of each kind per
    /// [`WINDOW_MS`], the latest one. It counts as published.
    ///
    /// Asked once for each message the task may publish. `other_due`: something else is due, and
    /// is published if this gives nothing. Then a refusal never follows another one: they take one
    /// message in two at most.
    pub fn next_refusal(&mut self, now_ms: u64, other_due: bool) -> Option<Refusal> {
        if self.refusal_went_last && other_due {
            self.refusal_went_last = false;
            return None;
        }
        let refusal = [&mut self.stop_report, &mut self.other_report]
            .into_iter()
            .find_map(|report| {
                if report.refusal.is_none() || !report.place.take(now_ms) {
                    return None;
                }
                report.refusal.take()
            });
        self.refusal_went_last |= refusal.is_some();
        refusal
    }
}

/// The command of `topic`, `None` outside `<base>/set/` and for an unknown name.
fn row_of(base_topic: &str, topic: &str) -> Option<&'static CommandRow> {
    let suffix = topic.strip_prefix(base_topic)?.strip_prefix("/set/")?;
    COMMANDS.iter().find(|row| row.suffix == suffix)
}

struct InvalidPayload;

/// Decimal digits only, at most `u32::MAX`.
fn number(text: &[u8]) -> Result<u32, InvalidPayload> {
    if text.is_empty() {
        return Err(InvalidPayload);
    }
    text.iter()
        .try_fold(0u32, |n, b| {
            let digit = char::from(*b).to_digit(10)?;
            n.checked_mul(10)?.checked_add(digit)
        })
        .ok_or(InvalidPayload)
}

/// The command of a payload; `Ok(None)` for a `0` with nothing to remove. No range is checked: that
/// is the charger's, as over HTTP.
fn parse(
    accepts: Accepts,
    payload: &[u8],
    limit: Option<LimitValue>,
    range_unit: RangeUnit,
) -> Result<Option<Command>, InvalidPayload> {
    if payload.len() > PAYLOAD_MAX {
        return Err(InvalidPayload);
    }
    let text = payload.trim_ascii();
    let command = match accepts {
        Accepts::Press(command) if text == b"PRESS" => command,
        Accepts::Press(_) => return Err(InvalidPayload),
        Accepts::ChargeEnabled if text == b"ON" => Command::Resume,
        Accepts::ChargeEnabled if text == b"OFF" => Command::Pause,
        Accepts::ChargeEnabled => return Err(InvalidPayload),
        Accepts::Mode => [Mode::Normal, Mode::Off, Mode::Solar, Mode::Scheduled]
            .into_iter()
            .find(|mode| mode_name(*mode).as_bytes() == text)
            .map(Command::SetMode)
            .ok_or(InvalidPayload)?,
        Accepts::CurrentLimitMa => Command::SetPermanentLimit {
            limit_ma: number(text)?,
        },
        Accepts::TemporaryLimit => {
            let mut parts = text.splitn(2, |b| *b == b' ');
            let limit_ma = number(parts.next().unwrap_or_default())?;
            match parts.next() {
                Some(duration) => Command::SetTemporaryLimit {
                    limit_ma,
                    duration_s: number(duration)?,
                },
                None if limit_ma == 0 => Command::ClearTemporaryLimit,
                None => return Err(InvalidPayload),
            }
        }
        Accepts::BoostS => match number(text)? {
            0 => Command::StopBoost,
            s => Command::Boost {
                duration_s: Some(s),
            },
        },
        Accepts::SessionLimitWh => match number(text)? {
            0 if matches!(limit, Some(LimitValue::EnergyWh(_))) => Command::ClearSessionLimit,
            0 => return Ok(None),
            wh => Command::SetSessionLimit(LimitValue::EnergyWh(wh)),
        },
        Accepts::SessionLimitS => match number(text)? {
            0 if matches!(limit, Some(LimitValue::DurationS(_))) => Command::ClearSessionLimit,
            0 => return Ok(None),
            s => Command::SetSessionLimit(LimitValue::DurationS(s)),
        },
        Accepts::SessionLimitSocPct => match number(text)? {
            0 if matches!(limit, Some(LimitValue::SocPct(_))) => Command::ClearSessionLimit,
            0 => return Ok(None),
            pct => Command::SetSessionLimit(LimitValue::SocPct(pct)),
        },
        Accepts::SessionLimitRange => match number(text)? {
            0 if matches!(limit, Some(LimitValue::RangeKm(_) | LimitValue::RangeMi(_))) => {
                Command::ClearSessionLimit
            }
            0 => return Ok(None),
            range => Command::SetSessionLimit(match range_unit {
                RangeUnit::Km => LimitValue::RangeKm(range),
                RangeUnit::Mi => LimitValue::RangeMi(range),
            }),
        },
    };
    Ok(Some(command))
}
