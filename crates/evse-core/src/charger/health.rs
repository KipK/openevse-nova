//! What Nova reports of the controller's own protections (change `m3-controller-health`): its
//! safety checks, its fault counts, and the current it lowers when it is hot. Nothing here reaches
//! a command: the controller keeps the thermal protection (design D1, D7).
use rapi::link::{CheckState, SafetyCheck, Snapshot};
use rapi::typed::{FaultCounters, Temperatures};

/// The controller lowers its current when it is hot, and restores it at these temperatures, in
/// 0.1 °C (design F2, from the source of 8.2 and 9.0): ambient sensors, infrared sensor.
const RESTORE_AMBIENT_DC: i16 = 620;
const RESTORE_INFRARED_DC: i16 = 600;

/// Not in [`ChargerState`](super::ChargerState), which is copied for every stream client: these
/// change rarely (design D3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControllerHealth {
    /// Every check, in [`SafetyCheck::ALL`] order.
    pub checks: [(SafetyCheck, CheckState); SafetyCheck::ALL.len()],
    /// `None` until read; a failed reading keeps the last ones.
    pub fault_counters: Option<FaultCounters>,
}

impl ControllerHealth {
    pub(super) fn of(snapshot: &Snapshot) -> ControllerHealth {
        ControllerHealth {
            checks: SafetyCheck::ALL.map(|check| (check, snapshot.check_state(check))),
            fault_counters: snapshot.fault_counters.map(|o| o.value),
        }
    }

    /// Warning `safety_check_disabled`: a check is off, other than the GFI self-test.
    pub fn safety_check_disabled(&self) -> bool {
        self.checks
            .iter()
            .any(|(check, state)| *state == CheckState::Off && check.warns_when_off())
    }
}

/// The currents of a controller that charges or is ready to, in A.
#[derive(Clone, Copy, Debug)]
pub(super) struct Currents {
    pub(super) applied_a: u8,
    /// The last target it answered to ([`rapi::link::Link::current_applied_for`]).
    pub(super) asked_a: u8,
    /// `$GC` field 4, cable rating included.
    pub(super) max_a: u8,
}

/// The current applied, if the temperature is what lowers it (design D2): below what Nova asked
/// for and below the maximum, on a controller that is still too hot to restore it. RAPI has no flag
/// for it.
pub(super) fn reduced_by_temperature(
    currents: Currents,
    temperatures: &Temperatures,
) -> Option<u8> {
    let Currents {
        applied_a,
        asked_a,
        max_a,
    } = currents;
    (applied_a < asked_a.min(max_a) && is_hot(temperatures)).then_some(applied_a)
}

fn is_hot(t: &Temperatures) -> bool {
    let above = |sensor: Option<i16>, restore_dc| sensor.is_some_and(|dc| dc > restore_dc);
    above(t.ds3231_deci_c, RESTORE_AMBIENT_DC)
        || above(t.mcp9808_deci_c, RESTORE_AMBIENT_DC)
        || above(t.tmp007_deci_c, RESTORE_INFRARED_DC)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reduced(max_a: u8, [ds3231, mcp9808, tmp007]: [Option<i16>; 3]) -> Option<u8> {
        let currents = Currents {
            applied_a: 12,
            asked_a: 20,
            max_a,
        };
        let temperatures = Temperatures {
            ds3231_deci_c: ds3231,
            mcp9808_deci_c: mcp9808,
            tmp007_deci_c: tmp007,
        };
        reduced_by_temperature(currents, &temperatures)
    }

    #[test]
    fn each_sensor_has_its_restore_temperature() {
        assert_eq!(reduced(24, [Some(620), Some(620), Some(600)]), None);
        assert_eq!(reduced(24, [Some(621), None, None]), Some(12));
        assert_eq!(reduced(24, [None, Some(621), None]), Some(12));
        assert_eq!(reduced(24, [None, None, Some(601)]), Some(12));
        assert_eq!(reduced(24, [None; 3]), None);
    }

    /// The cable just read, before Nova asks for its rating.
    #[test]
    fn current_at_the_maximum_is_not_reduced() {
        assert_eq!(reduced(12, [Some(660), None, None]), None);
        assert_eq!(reduced(13, [Some(660), None, None]), Some(12));
    }
}
