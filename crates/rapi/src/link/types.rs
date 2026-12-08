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
    /// Charge at up to `current_a` amps. Values below 6 A are treated as `Pause`.
    Run {
        current_a: u8,
    },
    Pause,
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
    /// The controller rejected an essential read (`$GV`, `$GE`, `$GC`, `$GS`). Nothing is
    /// sent until the next `$AB`.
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
    SetCurrent {
        current_a: u8,
    },
    Sleep,
    Enable,
    ClearBootLock,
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
    /// `$AB` received (`lost_notice: false`) or a reboot inferred while synced.
    ControllerRebooted {
        lost_notice: bool,
    },
    /// The controller fell back to 6 A: reported by `$GY` at resync (`while_away`) or by
    /// a `$NK` pulse reply.
    HeartbeatMissed {
        while_away: bool,
    },
    /// `$GY`/`$SY` rejected or not echoing `<interval> 6`: the charging gate must close.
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
}

/// Why a core request was refused without sending anything (used by feature requests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    LinkDown,
    UnsupportedByController,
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
