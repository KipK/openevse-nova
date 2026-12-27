//! The settings that the controller keeps in its own memory, and its restart (changes
//! `m3-cable-current-detection` D8, D9 and `m3-controller-installer-tools` D10, D12, D13):
//! `installer/controller`, `installer/controller/calibration`, `installer/controller/display` and
//! `installer/controller/restart`. Every write is one [`InstallerCommand`], and goes the same way:
//!
//! 1. [`crate::route`] reads the body once access is granted: one setting of the resource, with its
//!    confirmation;
//! 2. [`ask`]: the link synced, the slot free and nothing else holding the charger, the bounds of a
//!    maximum, then the grant, last;
//! 3. the charger loop hands it to the link and takes its outcome
//!    ([`crate::queue::Slots::installer_to_link`], [`crate::queue::Slots::installer_from_link`]);
//! 4. [`answer`] until it gives the outcome, then [`render()`] with the values read back.
//!
//! Nothing is stored in Nova: what is shown is [`ControllerView`], from the last readings of the
//! link.

use evse_core::charger::Charger;
use rapi::link::{variant, Health, InstallerNotSent, InstallerOutcome, SafetyCheck};
use rapi::{InstallerCommand, ServiceLevel};
use serde::Serialize;

use crate::auth::GrantedCommand;
use crate::dto::{CalibrationUpdate, ControllerUpdate, DisplayType};
use crate::error::ApiError;
use crate::installer_auth::InstallerAuth;
use crate::queue::{InstallerWait, Slots};
use crate::render::{self, BufferFull, EmptyDoc, Reply};
use crate::route::parse;
use crate::state::{check_value, FaultCountsDoc};
use crate::ws::check_name;

/// The resource that a route shows or changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource {
    Settings,
    Calibration,
    Display,
    /// It has nothing to show.
    Restart,
}

/// The resource that `command` changes.
pub fn resource_of(command: InstallerCommand) -> Resource {
    match command {
        InstallerCommand::SetCalibration { .. } => Resource::Calibration,
        InstallerCommand::SetDisplayType(_) => Resource::Display,
        InstallerCommand::RestartController => Resource::Restart,
        InstallerCommand::SetCurrentPersistent(_)
        | InstallerCommand::SetHardwareMax(_)
        | InstallerCommand::HeartbeatAck
        | InstallerCommand::SetCableDetection(_)
        | InstallerCommand::SetSafetyCheck(..)
        | InstallerCommand::SetServiceLevel(_)
        | InstallerCommand::ResetFaultCounters => Resource::Settings,
    }
}

// ---- the request ---------------------------------------------------------------------------

/// The member that asks for `command`, which `confirm` repeats.
fn member(command: InstallerCommand) -> &'static str {
    if let InstallerCommand::SetSafetyCheck(check, _) = command {
        return check_name(check);
    }
    names!(command, InstallerCommand {
        SetCurrentPersistent => "max_current_ma",
        SetHardwareMax => "hardware_max_current_ma",
        HeartbeatAck => "heartbeat",
        SetCableDetection => "cable_detection",
        SetSafetyCheck => "safety_check",
        SetServiceLevel => "service_level",
        SetCalibration => "current_calibration",
        SetDisplayType => "display_type",
        ResetFaultCounters => "fault_counters",
        RestartController => "restart",
    })
}

/// Whether the request must repeat the name of the setting: it takes a protection away, or cannot be
/// undone. Without a default arm, so that a new command is decided on.
fn needs_confirmation(command: InstallerCommand) -> bool {
    match command {
        InstallerCommand::SetCableDetection(on) | InstallerCommand::SetSafetyCheck(_, on) => !on,
        InstallerCommand::SetHardwareMax(_) | InstallerCommand::ResetFaultCounters => true,
        InstallerCommand::SetCurrentPersistent(_)
        | InstallerCommand::HeartbeatAck
        | InstallerCommand::SetServiceLevel(_)
        | InstallerCommand::SetCalibration { .. }
        | InstallerCommand::SetDisplayType(_)
        | InstallerCommand::RestartController => false,
    }
}

const fn invalid(field: &'static str) -> ApiError {
    ApiError::InvalidField {
        field,
        min: None,
        max: None,
    }
}

const fn outside(field: &'static str, min: u32, max: u32) -> ApiError {
    ApiError::InvalidField {
        field,
        min: Some(min),
        max: Some(max),
    }
}

/// The controller takes whole amperes. More than fits is above every bound, which is said later.
fn whole_amps(field: &'static str, ma: u32) -> Result<u8, ApiError> {
    if !ma.is_multiple_of(1000) {
        return Err(invalid(field));
    }
    Ok(u8::try_from(ma / 1000).unwrap_or(u8::MAX))
}

fn calibration(c: CalibrationUpdate) -> Result<InstallerCommand, ApiError> {
    let CalibrationUpdate { scale, offset_ma } = c;
    for (field, value) in [("scale", scale), ("offset_ma", offset_ma)] {
        i16::try_from(value).map_err(|_| invalid(field))?;
    }
    Ok(InstallerCommand::SetCalibration { scale, offset_ma })
}

/// The one setting of `resource` that `body` asks for. Shape (400), a member of another resource
/// included, and `confirm` where nothing needs one; then none or several settings, the value, and
/// the confirmation (422).
pub(crate) fn parse_change(body: &[u8], resource: Resource) -> Result<InstallerCommand, ApiError> {
    use InstallerCommand::*;
    let r: ControllerUpdate = parse(body)?;
    let calibrates = usize::from(r.current_calibration.is_some());
    let displays = usize::from(r.display_type.is_some());
    let check = |check, on: Option<bool>| on.map(|on| Ok(SetSafetyCheck(check, on)));
    let asked = [
        r.cable_detection.map(|on| Ok(SetCableDetection(on))),
        r.max_current_ma
            .map(|ma| whole_amps("max_current_ma", ma).map(SetCurrentPersistent)),
        r.hardware_max_current_ma
            .map(|ma| whole_amps("hardware_max_current_ma", ma).map(SetHardwareMax)),
        r.service_level.map(|level| match level {
            1 => Ok(SetServiceLevel(ServiceLevel::L1)),
            2 => Ok(SetServiceLevel(ServiceLevel::L2)),
            _ => Err(outside("service_level", 1, 2)),
        }),
        check(SafetyCheck::Diode, r.diode),
        check(SafetyCheck::Vent, r.vent),
        check(SafetyCheck::Ground, r.ground),
        check(SafetyCheck::StuckRelay, r.stuck_relay),
        check(SafetyCheck::GfiSelfTest, r.gfi_self_test),
        check(SafetyCheck::Temperature, r.temperature),
        check(SafetyCheck::OverCurrent, r.over_current),
        check(SafetyCheck::BootLock, r.boot_lock),
        r.fault_counters.map(|count| match count {
            0 => Ok(ResetFaultCounters),
            _ => Err(outside("fault_counters", 0, 0)),
        }),
        r.current_calibration.map(calibration),
        r.display_type.map(|display| {
            Ok(SetDisplayType(match display {
                DisplayType::Colour => rapi::DisplayType::Colour,
                DisplayType::Monochrome => rapi::DisplayType::Monochrome,
            }))
        }),
    ];
    let count = asked.iter().flatten().count();
    let of_this_resource = match resource {
        Resource::Settings => count - calibrates - displays,
        Resource::Calibration => calibrates,
        Resource::Display => displays,
        Resource::Restart => 0,
    };
    let confirms_nothing = resource != Resource::Settings && r.confirm.is_some();
    if of_this_resource != count || confirms_nothing {
        return Err(ApiError::InvalidBody);
    }
    let mut asked = asked.into_iter().flatten();
    let (Some(command), None) = (asked.next(), asked.next()) else {
        return Err(invalid("setting"));
    };
    let command = command?;
    if needs_confirmation(command) && r.confirm.as_deref() != Some(member(command)) {
        return Err(ApiError::SettingNotConfirmed);
    }
    Ok(command)
}

/// Asks the charger loop for `command`, whose body was accepted; the glue then wakes it. `now_ms`:
/// the time of the HTTP request, from which the command has 3000 ms to leave. `view`: the last one
/// published. The checks made here are made again by the charger loop.
pub fn ask<'s>(
    auth: &mut InstallerAuth,
    slots: &'s Slots,
    command: InstallerCommand,
    authorization: Option<&[u8]>,
    view: &ControllerView,
    now_ms: u64,
) -> Result<InstallerWait<'s>, ApiError> {
    let refused = |reason| not_sent(reason, command);
    slots.installer_free(view.synced, now_ms).map_err(refused)?;
    view.check_maximum(command).map_err(refused)?;
    let granted: GrantedCommand = auth.grant(command, authorization, now_ms)?;
    slots.ask_installer(granted, now_ms).map_err(refused)
}

/// How the command of `wait` ended, once: `None` while it has not. After `Ok`, [`render()`] shows the
/// values read back.
pub fn answer(wait: &InstallerWait<'_>, now_ms: u64) -> Option<Result<(), ApiError>> {
    let outcome = wait.poll(now_ms)?;
    Some(match outcome {
        InstallerOutcome::AlreadySet | InstallerOutcome::Applied => Ok(()),
        InstallerOutcome::Refused => Err(ApiError::SettingRefused),
        InstallerOutcome::Unknown => Err(ApiError::OutcomeUnknown),
        InstallerOutcome::NotSent(reason) => Err(not_sent(reason, wait.command())),
    })
}

/// Nothing was sent.
fn not_sent(reason: InstallerNotSent, command: InstallerCommand) -> ApiError {
    match reason {
        // The grant outlives the time to send.
        InstallerNotSent::Busy | InstallerNotSent::Expired | InstallerNotSent::GrantExpired => {
            ApiError::Busy
        }
        InstallerNotSent::NotOffered | InstallerNotSent::NotCarried => ApiError::SettingRefused,
        // The body was checked for it: a fault of Nova.
        InstallerNotSent::Invalid => invalid(member(command)),
        InstallerNotSent::LinkNotReady => match command {
            InstallerCommand::RestartController => ApiError::LinkNotReady,
            _ => ApiError::ControllerStateUnknown,
        },
        InstallerNotSent::StateUnknown => ApiError::ControllerStateUnknown,
        InstallerNotSent::OutOfRange { min_a, max_a } => ApiError::LimitOutOfRange {
            min_ma: milliamps(min_a),
            max_ma: milliamps(max_a),
        },
        InstallerNotSent::LimitsNotSet => ApiError::LimitsNotSet,
        InstallerNotSent::VehicleConnected => ApiError::VehicleConnected,
        InstallerNotSent::ChargeInProgress => ApiError::ChargeInProgress,
        InstallerNotSent::StuckRelay => ApiError::StuckRelay,
        InstallerNotSent::TooSoon { retry_after_s } => ApiError::TooSoon { retry_after_s },
    }
}

fn milliamps(a: u8) -> u32 {
    u32::from(a) * 1000
}

// ---- the answer ----------------------------------------------------------------------------

/// A setting as the last readings show it. `value` is null until it was read, and where the
/// controller does not tell it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Setting<T> {
    value: Option<T>,
    changeable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct ServiceLevelDoc {
    value: Option<u8>,
    /// The controller found it by itself.
    detected: Option<bool>,
    changeable: bool,
}

/// `installer/controller`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct SettingsDoc {
    cable_detection: Setting<bool>,
    max_current_ma: Setting<u32>,
    hardware_max_current_ma: Setting<u32>,
    service_level: ServiceLevelDoc,
    diode: Setting<bool>,
    vent: Setting<bool>,
    ground: Setting<bool>,
    stuck_relay: Setting<bool>,
    gfi_self_test: Setting<bool>,
    temperature: Setting<bool>,
    over_current: Setting<bool>,
    boot_lock: Setting<bool>,
    fault_counters: Setting<FaultCountsDoc>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct CalibrationValue {
    scale: i16,
    offset_ma: i16,
}

/// `installer/controller/calibration`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct CalibrationDoc {
    current_calibration: Setting<CalibrationValue>,
}

/// `installer/controller/display`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct DisplayDoc {
    display_type: Setting<DisplayType>,
}

/// The settings of the controller as the link last read them, for core 0. The charger loop publishes
/// it with each snapshot, and before the outcome of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControllerView {
    synced: bool,
    /// The bounds of the two maximums, in A.
    maximum: Result<(u8, u8), InstallerNotSent>,
    hardware_maximum: Result<(u8, u8), InstallerNotSent>,
    settings: SettingsDoc,
    calibration: CalibrationDoc,
    display: DisplayDoc,
}

impl ControllerView {
    pub fn of(charger: &Charger) -> Self {
        let link = charger.link();
        let snapshot = link.snapshot();
        let flags = snapshot.settings.map(|s| s.value.flags);
        let bounds = |command| link.installer_maximum_bounds(command);
        let maximum = bounds(InstallerCommand::SetCurrentPersistent(0));
        let hardware_maximum = bounds(InstallerCommand::SetHardwareMax(0));
        // Until the first sync nothing tells what the controller has.
        let offered = |command: InstallerCommand| flags.is_some() && command.offered_by(snapshot);
        let check = |check| Setting {
            value: check_value(snapshot.check_state(check)),
            changeable: offered(InstallerCommand::SetSafetyCheck(check, true)),
        };
        ControllerView {
            synced: link.health() == Health::Up,
            maximum,
            hardware_maximum,
            settings: SettingsDoc {
                cable_detection: Setting {
                    value: snapshot.cable_detection(),
                    changeable: offered(InstallerCommand::SetCableDetection(true)),
                },
                max_current_ma: Setting {
                    value: snapshot.controller_max_a.map(|a| milliamps(a.value)),
                    changeable: offered(InstallerCommand::SetCurrentPersistent(0)),
                },
                hardware_max_current_ma: Setting {
                    value: snapshot.hardware_max_a().map(milliamps),
                    changeable: hardware_maximum != Err(InstallerNotSent::NotOffered),
                },
                service_level: ServiceLevelDoc {
                    value: flags.map(variant::service_level),
                    detected: flags.map(variant::service_level_detected),
                    changeable: offered(InstallerCommand::SetServiceLevel(ServiceLevel::L2)),
                },
                diode: check(SafetyCheck::Diode),
                vent: check(SafetyCheck::Vent),
                ground: check(SafetyCheck::Ground),
                stuck_relay: check(SafetyCheck::StuckRelay),
                gfi_self_test: check(SafetyCheck::GfiSelfTest),
                temperature: check(SafetyCheck::Temperature),
                over_current: check(SafetyCheck::OverCurrent),
                boot_lock: check(SafetyCheck::BootLock),
                fault_counters: Setting {
                    value: snapshot.fault_counters.map(|c| c.value.into()),
                    changeable: offered(InstallerCommand::ResetFaultCounters),
                },
            },
            calibration: CalibrationDoc {
                current_calibration: Setting {
                    value: snapshot.calibration.map(|c| CalibrationValue {
                        scale: c.value.scale,
                        offset_ma: c.value.offset_ma,
                    }),
                    changeable: offered(InstallerCommand::SetCalibration {
                        scale: 0,
                        offset_ma: 0,
                    }),
                },
            },
            display: DisplayDoc {
                display_type: Setting {
                    value: flags.map(|f| match variant::monochrome_display(f) {
                        true => DisplayType::Monochrome,
                        false => DisplayType::Colour,
                    }),
                    changeable: offered(InstallerCommand::SetDisplayType(
                        rapi::DisplayType::Colour,
                    )),
                },
            },
        }
    }

    /// The bounds of a maximum, by the rule of the link, which checks them again as the frame leaves.
    fn check_maximum(&self, command: InstallerCommand) -> Result<(), InstallerNotSent> {
        let (a, bounds) = match command {
            InstallerCommand::SetCurrentPersistent(a) => (a, self.maximum),
            InstallerCommand::SetHardwareMax(a) => (a, self.hardware_maximum),
            _ => return Ok(()),
        };
        let (min_a, max_a) = bounds?;
        if (min_a..=max_a).contains(&a) {
            Ok(())
        } else {
            Err(InstallerNotSent::OutOfRange { min_a, max_a })
        }
    }
}

/// 200: the whole resource, of a GET as after a change; `{}` for a restart.
pub fn render(
    resource: Resource,
    view: &ControllerView,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match resource {
        Resource::Settings => render::json(200, &view.settings, buf),
        Resource::Calibration => render::json(200, &view.calibration, buf),
        Resource::Display => render::json(200, &view.display, buf),
        Resource::Restart => render::json(200, &EmptyDoc {}, buf),
    }
}

#[cfg(test)]
mod tests;
