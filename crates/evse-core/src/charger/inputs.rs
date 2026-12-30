//! Link snapshot → resolver inputs (design D2). Moved from the `m1-rapi-link-and-constraints`
//! end-to-end test glue unchanged, with maximum ages derived from the link poll periods.
use rapi::link::{is_fault_state, Health, LinkConfig, Observed, Snapshot};

use crate::constraints::{CapState, Inputs, Reading, UserLimit};

/// A reading may miss this many polls before it is stale.
pub const READING_POLL_PERIODS: u32 = 3;

/// Maximum age of each snapshot reading entering the resolver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaxAges {
    /// Controller state (fault gate): 3 `$GS` periods, 15000 ms by default.
    pub state_ms: u32,
    /// Controller maximum and cable cap: 3 idle `$GC` periods (the slowest), 90000 ms by
    /// default.
    pub current_range_ms: u32,
}

impl MaxAges {
    pub fn from_link(cfg: &LinkConfig) -> MaxAges {
        MaxAges {
            state_ms: cfg.polls.status_ms.saturating_mul(READING_POLL_PERIODS),
            current_range_ms: cfg
                .polls
                .current_range_idle_ms
                .saturating_mul(READING_POLL_PERIODS),
        }
    }
}

fn reading<T, U>(o: &Observed<T>, max_age_ms: u32, f: impl Fn(&T) -> U) -> Reading<U> {
    Reading {
        value: f(&o.value),
        observed_at_ms: o.observed_at_ms,
        max_age_ms,
    }
}

fn amps_to_ma(a: u8) -> u32 {
    u32::from(a) * 1000
}

/// Resolver inputs from the link snapshot and health at `now_ms`. Never-observed values
/// stay `None` (stale for the resolver). Comms loss is the controller's heartbeat
/// fallback, so `link_up` is false only while the link is down.
pub fn resolver_inputs(
    snapshot: &Snapshot,
    health: Health,
    ages: MaxAges,
    now_ms: u64,
    installer_max_ma: u32,
    user: UserLimit,
    mode_off: bool,
) -> Inputs {
    Inputs {
        now_ms,
        installer_max_ma,
        controller_max_ma: snapshot
            .controller_max_a
            .as_ref()
            .map(|o| reading(o, ages.current_range_ms, |a| amps_to_ma(*a))),
        cable_cap_ma: snapshot
            .cable_cap_a
            .as_ref()
            .map(|o| reading(o, ages.current_range_ms, |a| a.map(amps_to_ma))),
        user,
        link_up: health != Health::Down,
        controller_fault: snapshot
            .state
            .as_ref()
            .map(|o| reading(o, ages.state_ms, |st| is_fault_state(*st))),
        heartbeat_available: snapshot.heartbeat_available,
        controller_supported: health != Health::Unsupported,
        mode_off,
        // Not a link reading: the charger sets it from its update hold.
        firmware_update: false,
        // Set by the charger too, from its user state.
        session_limit_reached: false,
        // Set by the charger too, from who decides.
        waits_for_schedule: false,
        // Set by the charger too, from its badge access.
        needs_badge: false,
        // Set by the charger too, from its option and the start given.
        needs_start: false,
        // Not wired yet: the shedder sets it in the charger (`m2-load-shedding` group 3).
        load_shedding: CapState::Absent,
        // Set by the charger, like the one above.
        solar: CapState::Absent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constraints::{resolve, ControllerTarget, Gate};

    const USER: UserLimit = UserLimit {
        permanent_ma: 16_000,
        temporary: None,
    };

    fn ages() -> MaxAges {
        MaxAges::from_link(&LinkConfig::default())
    }

    fn inputs(snapshot: &Snapshot, health: Health) -> Inputs {
        resolver_inputs(snapshot, health, ages(), 10_000, 32_000, USER, false)
    }

    fn observed<T>(value: T, observed_at_ms: u64) -> Option<Observed<T>> {
        Some(Observed {
            value,
            observed_at_ms,
        })
    }

    fn synced_snapshot() -> Snapshot {
        Snapshot {
            sync_generation: 1,
            heartbeat_available: true,
            state: observed(0x03, 9000),
            controller_max_a: observed(32, 8000),
            cable_cap_a: observed(Some(20), 8000),
            ..Snapshot::default()
        }
    }

    #[test]
    fn max_ages_derive_from_the_poll_periods() {
        assert_eq!(
            ages(),
            MaxAges {
                state_ms: 15_000,
                current_range_ms: 90_000,
            }
        );
        let mut cfg = LinkConfig::default();
        cfg.polls.status_ms = u32::MAX;
        assert_eq!(MaxAges::from_link(&cfg).state_ms, u32::MAX, "saturates");
    }

    #[test]
    fn link_down_means_link_up_false() {
        let i = inputs(&synced_snapshot(), Health::Down);
        assert!(!i.link_up);
        assert!(i.controller_supported);
        for health in [Health::Syncing, Health::Up, Health::Unsupported] {
            assert!(inputs(&synced_snapshot(), health).link_up, "{health:?}");
        }
    }

    #[test]
    fn unsupported_means_controller_supported_false() {
        let i = inputs(&synced_snapshot(), Health::Unsupported);
        assert!(!i.controller_supported);
        assert!(i.link_up);
        let r = resolve(&i);
        assert!(r.closed.contains(Gate::UnsupportedController));
        assert_eq!(r.target, ControllerTarget::Pause);
    }

    #[test]
    fn never_observed_values_are_none() {
        let i = inputs(&Snapshot::default(), Health::Syncing);
        assert_eq!(i.controller_max_ma, None);
        assert_eq!(i.cable_cap_ma, None);
        assert_eq!(i.controller_fault, None);
        assert!(!i.heartbeat_available);
    }

    #[test]
    fn observed_values_map_with_their_ages() {
        let i = inputs(&synced_snapshot(), Health::Up);
        assert_eq!(
            i.controller_max_ma,
            Some(Reading {
                value: 32_000,
                observed_at_ms: 8000,
                max_age_ms: 90_000,
            })
        );
        assert_eq!(i.cable_cap_ma.map(|r| r.value), Some(Some(20_000)));
        assert_eq!(
            i.controller_fault,
            Some(Reading {
                value: false,
                observed_at_ms: 9000,
                max_age_ms: 15_000,
            })
        );
        assert!(i.heartbeat_available);
        assert_eq!(
            (i.now_ms, i.installer_max_ma, i.user),
            (10_000, 32_000, USER)
        );
        assert!(!i.mode_off);
        // No cable limit reported: observed, inner `None`.
        let s = Snapshot {
            cable_cap_a: observed(None, 8000),
            ..synced_snapshot()
        };
        assert_eq!(
            inputs(&s, Health::Up).cable_cap_ma.map(|r| r.value),
            Some(None)
        );
    }

    #[test]
    fn fault_states_close_the_fault_gate() {
        for (state, fault) in [
            (0x03, false),
            (0x04, true),
            (0x0C, true),
            (0x11, true),
            (0xFE, false),
        ] {
            let s = Snapshot {
                state: observed(state, 9000),
                ..synced_snapshot()
            };
            assert_eq!(
                inputs(&s, Health::Up).controller_fault.map(|r| r.value),
                Some(fault),
                "{state:#04x}"
            );
        }
    }
}
