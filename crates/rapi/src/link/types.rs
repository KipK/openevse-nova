use super::variant::SafetyCheck;

/// What the core wants the controller to do (design D3). Level-triggered: the link sends
/// `$SC n V`, `$FS` or `$FE` whenever the controller differs from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// Sync generation of the snapshot the target was derived from
    /// ([`Snapshot::sync_generation`](super::Snapshot)). Targets of another generation
    /// are ignored.
    pub generation: u32,
    pub kind: TargetKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// Charge at up to `current_a` amps. Values below 6 A are treated as `Pause`. `start`
    /// says whether the link may end a pause (change `m1-charge-control`, design D4).
    Run { current_a: u8, start: Start },
    /// `$FS`. Never `$SB`.
    Pause,
    /// `$FS`, then `$SB` once the controller sleeps by it: a boot-locked controller cannot say
    /// whether a vehicle is there. Never `$FE` (change `m2-session-limits`, design D4b).
    PauseUnlock,
}

/// Start policy of a run target: whether the link may release the boot lock (`$SB`) and
/// resume a sleeping controller (`$FE`). The link never resumes on its own: ending a pause
/// is the core's decision (design D4, closes safety finding F3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Neither `$SB` nor `$FE`: a stop (Nova's, the user's or the controller's own) is held.
    Hold,
    /// `$SB` per "Boot lock is released last", no `$FE`: the normal case.
    Unlock,
    /// `$SB`, then `$FE` once the current is applied, while the controller sleeps (0xFE) or
    /// was paused by Nova in this generation.
    Wake,
    /// As `Wake`, with the charger switched off (`$FD`) for a time before its `$FE`, if the
    /// controller allows it (change `m3-disable-while-paused`, design D4).
    WakeAfter(SwitchOff),
}

impl Start {
    /// Whether the link may send `$FE`.
    pub fn wakes(self) -> bool {
        matches!(self, Self::Wake | Self::WakeAfter(_))
    }
}

/// How long the charger stays switched off: the two values of a vehicle wake (change
/// `m3-disable-while-paused`, design D3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchOff {
    TenSeconds,
    ThirtySeconds,
}

impl SwitchOff {
    pub(super) fn ms(self) -> u64 {
        match self {
            Self::TenSeconds => 10_000,
            Self::ThirtySeconds => 30_000,
        }
    }
}

/// `$FS` or `$FE`, as recorded in [`RunCommand`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOp {
    Sleep,
    Enable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    /// Sent, no final answer yet.
    Pending,
    /// `$OK`.
    Accepted,
    /// `$NK` with the matching sequence id: final, never retried.
    Refused,
    /// The last attempt timed out or got a bare `$NK`; the controller may or may not have
    /// executed it.
    Unconfirmed,
}

/// The latest `$FS`/`$FE` of the current controller boot (design D4 "run-command level").
/// A level, so it survives event-queue overflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunCommand {
    pub op: RunOp,
    /// When the latest attempt was taken by the runtime.
    pub sent_at_ms: u64,
    pub outcome: RunOutcome,
    /// An active state (0x01..=0x03) was received after the outcome (final reply or last
    /// failed attempt). An `$AT` received while the command was pending does not count: it
    /// may have left the controller before the command was processed.
    pub active_after_outcome: bool,
    /// A state other than sleeping (0xFE, or a 0xFF that is Nova's) was received after the
    /// outcome, 0x00 included (as for `active_after_outcome`, a reading while pending does not
    /// count). After a `$FS` it shows the controller left the sleep that `$FS` may have caused (a press
    /// under the boot lock, `Enable()`, wakes it into 0x00): a later sleep is not the
    /// `$FS`'s (change `m1-charge-control` D5, task 6.7).
    pub not_asleep_after_outcome: bool,
}

/// Link health (design D6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    /// Resync in progress: after start, a controller reboot or a link recovery.
    Syncing,
    /// Synced: control commands, heartbeat and polls run.
    Up,
    /// Consecutive failures: only a `$GV` probe is sent, no pulse, no control.
    Down,
    /// The controller refused an essential read (`$GV`, `$GE`, `$GC`, `$GS`): twice in a resync
    /// step, or `$GS` three times in a row while synced. Nothing is sent until the next `$AB`.
    Unsupported,
}

/// The command an event refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandKind {
    GetVersion,
    GetHeartbeat,
    /// `$SY <interval> 6`.
    SetHeartbeat,
    /// Bare `$SY`.
    HeartbeatPulse,
    SetVoltage,
    GetSettings,
    GetCurrentRange,
    GetState,
    GetMeter,
    GetEnergy,
    GetTemperatures,
    GetFaultCounters,
    GetCalibration,
    SetCurrent {
        current_a: u8,
    },
    Sleep,
    Enable,
    Disable,
    ClearBootLock,
    /// `$FF <letter> <0|1>`.
    SetFeature,
    /// A debug-console command (change `m1-debug-console`), not the link's own.
    Console,
    /// An installer command (change `m3-cable-current-detection`).
    Installer,
    /// `$F0`, `$FP` or `$FB` of the link's own (change `m4-controller-display`).
    Display,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailReason {
    /// The last attempt got no reply in time.
    Timeout,
    /// The last attempt was answered by a `$NK` without sequence id.
    ControllerChecksumError,
    /// The controller rebooted (`$AB` or a detected lost reboot notice).
    ControllerRebooted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// `$AB` with a POST-failure postcode (0x07, 0x08, 0x09, 0x11 on SAMD): the
    /// controller is stuck until a power cycle.
    PostFailed { postcode: u8 },
    /// `$GS`/`$AT` entered a fault state (0x04..=0x11). Reported on entry
    /// only. Nova never tries to clear it, and sends no `$FS`/`$FE` while it lasts:
    /// `$FS` would move the controller out of the fault state into sleeping.
    ControllerState { state: u8 },
}

/// Identifies a [`Link::request_feature`](super::Link::request_feature) call in its
/// [`LinkEvent::FeatureDone`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestId(pub u32);

/// How a feature request ended (spec "EEPROM-writing commands are read-verified").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureOutcome {
    /// The first `$GE` read already showed the requested state: no `$FF` was sent.
    AlreadySet,
    /// A `$GE` read after `$FF` showed the requested state.
    Applied,
    /// Two `$FF` answered `$NK` with their sequence id and none `$OK`: the letter is not
    /// compiled in this build. Final, not retried.
    WriteRefused,
    /// The `$GE` read of the request answered `$NK` with its sequence id. Final, not retried.
    RejectedByController,
    /// The attempts are used up (3 `$FF`), one of them at least answered `$OK`, and `$GE`
    /// still shows the old state. The controller does not follow: do not ask again blindly
    /// (each `$FF` is an EEPROM write).
    NotFollowed,
    /// No verdict: no `$FF` got a usable answer, or the request was cancelled before it could
    /// be verified (the link went down, the controller rebooted, the sync generation changed
    /// or the controller was found unsupported). The flag may or may not have changed; a later
    /// request is fine.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootLockRefusal {
    /// `$SB` answered `$OK 1`: the controller is in a fault. Retried after a later `$GS`
    /// shows no fault.
    ControllerFault,
    /// `$SB` answered `$NK`: boot lock not compiled in. Never retried in this boot.
    NotSupported,
}

/// Edge events for the core. The snapshot stays the source of truth: events may be
/// dropped on overflow (see [`Counters::events_dropped`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    /// Resync complete; targets must now carry this generation.
    Synced {
        generation: u32,
    },
    Down,
    /// An installer command ended, answered or not, and the link resyncs for it: neither a link cut
    /// nor a reported reboot, though the controller may have rebooted meanwhile (change
    /// `m3-cable-current-detection`, D3).
    InstallerResync,
    /// `$AB` received (`lost_notice: false`) or a reboot inferred while synced.
    ControllerRebooted {
        lost_notice: bool,
    },
    /// The controller fell back to 6 A: reported by `$GY` at resync (`while_away`) or by
    /// a `$NK` pulse reply.
    HeartbeatMissed {
        while_away: bool,
    },
    /// `$GY`/`$SY` refused (twice in a resync step) or not echoing `<interval> 6`: the charging gate
    /// must close.
    HeartbeatUnavailable,
    Unsupported,
    /// Reply to `$SC n V`: `applied_a` is the current in force (`None` if the reply
    /// carried no value).
    CurrentApplied {
        requested_a: u8,
        applied_a: Option<u8>,
    },
    /// A command could not complete. Emitted when the link goes down and when the
    /// controller reboots with a command in flight.
    CommandFailed {
        command: CommandKind,
        reason: FailReason,
    },
    BootLockRefused(BootLockRefusal),
    Fault(Fault),
    Button {
        long_press: bool,
    },
    /// No current-generation target refreshed within the target TTL: pulses stopped.
    TargetStale,
    /// Resync `$GE` shows a controller safety check disabled, one that
    /// [warrants a warning](SafetyCheck::warns_when_off). Reported after every resync, never acted
    /// upon (owner decision Q2). [`Snapshot::check_state`](super::Snapshot::check_state) tells all.
    SafetyCheckDisabled(SafetyCheck),
    /// `$GV` reports a version outside the tested generations (8, 9) or none parseable:
    /// everything still runs and `$GE` flags are read with the nearest known table (D10).
    UntestedController,
    /// Completion of a [`Link::request_feature`](super::Link::request_feature) call.
    FeatureDone {
        id: RequestId,
        outcome: FeatureOutcome,
    },
}

/// Why a core request was refused without sending anything (used by feature requests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    /// "controller link down".
    LinkDown,
    /// Resync in progress: retry after the next `Synced`.
    NotSynced,
    /// Unknown or untested variant, a letter absent from this generation, or a
    /// controller found unsupported (D10).
    UnsupportedByController,
    /// Everything but the front button is an installer-only operation, in both directions (change
    /// `m3-controller-installer-tools`, D4).
    Forbidden,
    /// Another feature request is still in progress (one at a time).
    Busy,
}

/// Diagnostics. Every dropped input is counted here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub corrupt_frames: u32,
    pub unchecked_frames: u32,
    pub malformed_frames: u32,
    pub over_long_lines: u32,
    /// Replies whose sequence id does not match the command in flight.
    pub stale_replies: u32,
    /// Replies received with no command in flight.
    pub unsolicited_replies: u32,
    /// Matched replies whose payload could not be parsed.
    pub bad_payloads: u32,
    /// Targets received while not synced or tagged with another generation.
    pub ignored_targets: u32,
    pub events_dropped: u32,
    /// Commands the codec refused to encode (unreachable by construction).
    pub encode_errors: u32,
}
