//! The operations the scheduler can pick, and how each maps to a codec command.
use super::config::LinkConfig;
use super::display::DisplayOp;
use super::types::{CommandKind, SwitchOff, TargetKind};
use crate::command::{Command, Feature};

/// Resync steps in order (design D8). `Sy` is only visited when `$GY` differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Gv,
    Gy,
    Sy,
    Sv,
    Ge,
    Gc,
    Gs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Poll {
    Meter,
    Status,
    Temperatures,
    CurrentRange,
    FaultCounters,
    Calibration,
}

impl Poll {
    pub(crate) const ALL: [Poll; 6] = [
        Poll::Meter,
        Poll::Status,
        Poll::Temperatures,
        Poll::CurrentRange,
        Poll::FaultCounters,
        Poll::Calibration,
    ];

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// What the link reads for an installer command (change `m3-controller-installer-tools`, D6, D12,
/// D13): `$GE`, or a value that is also polled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueReading {
    Settings,
    Polled(Poll),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    /// Re-send of the target in force right after `$AB` (design D8), any generation.
    RebootResend(TargetKind),
    /// Resync step; `Gv` is also the probe while down. The `Sv` step is taken as
    /// [`Op::SetVoltage`], which carries its value.
    Resync(Step),
    /// `$SV <mv>` (change `m2-grid-voltage`, design D3): the value is fixed when the frame is
    /// taken, and every answer is judged against it, never against the input at reply time.
    /// `resync`: the resync step, otherwise a re-send while synced.
    SetVoltage {
        mv: u32,
        resync: bool,
    },
    SetCurrent(u8),
    Sleep,
    Enable,
    Disable(SwitchOff),
    /// `$SY <interval> 6` clearing a missed pulse (design D7).
    HeartbeatClear,
    Pulse,
    ClearBootLock,
    /// `$GE` read of a feature request, before any `$FF` and after each `$FF` attempt.
    FeatureRead,
    /// `$FF <letter> <0|1>`, only after a `$GE` read showed the other state.
    FeatureWrite(Feature, bool),
    Poll(Poll),
    /// The one `$GU` read of [`Link::request_energy_read`](super::Link::request_energy_read)
    /// (change `m2-phases-energy-meter`, design D8). Never periodic.
    EnergyRead,
    /// The pending console command (change `m1-debug-console`, design D5). Its
    /// `ConsoleCommand` lives in the link's console state; it has no `Command`.
    Console,
    /// The pending installer command (change `m3-cable-current-detection`, D2). It lives in the
    /// link's installer slot, which encodes it with its grant.
    Installer,
    /// A reading that decides for the installer command, sent for it.
    InstallerRead(ValueReading),
    /// `$SC n V`, the frame right after an installer write that changes the current (change
    /// `m3-controller-installer-tools`, D2), again until an answer gives the current in force.
    PutBack(u8),
    /// A command for the display (change `m4-controller-display`, D2), encoded from the screen
    /// wanted.
    Display(DisplayOp),
}

impl Op {
    /// The codec command of a link operation; `None` for [`Op::Console`], [`Op::Installer`] and
    /// [`Op::Display`], which the link encodes from their slots, and for `Op::Resync(Step::Sv)`,
    /// never taken.
    pub(crate) fn command(self, cfg: &LinkConfig) -> Option<Command> {
        let heartbeat = Command::Heartbeat {
            interval_s: cfg.heartbeat_interval_s,
        };
        Some(match self {
            Op::RebootResend(TargetKind::Run { current_a, .. })
            | Op::SetCurrent(current_a)
            | Op::PutBack(current_a) => Command::SetCurrentVolatile(current_a),
            Op::RebootResend(TargetKind::Pause | TargetKind::PauseUnlock) | Op::Sleep => {
                Command::Sleep
            }
            Op::Resync(Step::Gv) => Command::GetVersion,
            Op::Resync(Step::Gy) => Command::GetHeartbeat,
            Op::Resync(Step::Sy) | Op::HeartbeatClear => heartbeat,
            // Unreachable: taken as `Op::SetVoltage`.
            Op::Resync(Step::Sv) => return None,
            Op::SetVoltage { mv, .. } => Command::SetVoltage(mv),
            Op::Resync(Step::Ge) | Op::FeatureRead | Op::InstallerRead(ValueReading::Settings) => {
                Command::GetSettings
            }
            Op::FeatureWrite(feature, enabled) => Command::SetFeature { feature, enabled },
            Op::Resync(Step::Gc) | Op::Poll(Poll::CurrentRange) => Command::GetCurrentRange,
            Op::Resync(Step::Gs) | Op::Poll(Poll::Status) => Command::GetState,
            Op::Enable => Command::Enable,
            Op::Disable(_) => Command::Disable,
            Op::Pulse => Command::HeartbeatPulse,
            Op::ClearBootLock => Command::ClearBootLock,
            Op::Poll(Poll::Meter) => Command::GetMeter,
            Op::EnergyRead => Command::GetEnergy,
            Op::Poll(Poll::Temperatures) => Command::GetTemperatures,
            Op::Poll(Poll::FaultCounters) => Command::GetFaultCounters,
            Op::Poll(Poll::Calibration) => Command::GetCalibration,
            Op::InstallerRead(ValueReading::Polled(poll)) => return Op::Poll(poll).command(cfg),
            Op::Console | Op::Installer | Op::Display(_) => return None,
        })
    }

    pub(crate) fn kind(self) -> CommandKind {
        match self {
            Op::RebootResend(TargetKind::Run { current_a, .. })
            | Op::SetCurrent(current_a)
            | Op::PutBack(current_a) => CommandKind::SetCurrent { current_a },
            Op::RebootResend(TargetKind::Pause | TargetKind::PauseUnlock) | Op::Sleep => {
                CommandKind::Sleep
            }
            Op::Resync(Step::Gv) => CommandKind::GetVersion,
            Op::Resync(Step::Gy) => CommandKind::GetHeartbeat,
            Op::Resync(Step::Sy) | Op::HeartbeatClear => CommandKind::SetHeartbeat,
            Op::Resync(Step::Sv) | Op::SetVoltage { .. } => CommandKind::SetVoltage,
            Op::Resync(Step::Ge) | Op::FeatureRead | Op::InstallerRead(ValueReading::Settings) => {
                CommandKind::GetSettings
            }
            Op::FeatureWrite(..) => CommandKind::SetFeature,
            Op::Resync(Step::Gc) | Op::Poll(Poll::CurrentRange) => CommandKind::GetCurrentRange,
            Op::Resync(Step::Gs) | Op::Poll(Poll::Status) => CommandKind::GetState,
            Op::Enable => CommandKind::Enable,
            Op::Disable(_) => CommandKind::Disable,
            Op::Pulse => CommandKind::HeartbeatPulse,
            Op::ClearBootLock => CommandKind::ClearBootLock,
            Op::Poll(Poll::Meter) => CommandKind::GetMeter,
            Op::EnergyRead => CommandKind::GetEnergy,
            Op::Poll(Poll::Temperatures) => CommandKind::GetTemperatures,
            Op::Poll(Poll::FaultCounters) => CommandKind::GetFaultCounters,
            Op::Poll(Poll::Calibration) => CommandKind::GetCalibration,
            Op::InstallerRead(ValueReading::Polled(poll)) => Op::Poll(poll).kind(),
            Op::Console => CommandKind::Console,
            Op::Installer => CommandKind::Installer,
            Op::Display(_) => CommandKind::Display,
        }
    }
}
