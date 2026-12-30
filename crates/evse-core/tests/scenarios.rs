//! One test per scenario of spec `charge-constraints` (change `m1-rapi-link-and-constraints`).
//! "Arbitrary inputs" lives in `properties.rs`.

use evse_core::constraints::{
    resolve, CapSource, CapState, ControllerTarget, FaultStatus, Gate, Inputs, Reading,
    TemporaryLimit, UserLimit,
};

const NOW_MS: u64 = 10_000_000;
const MAX_AGE_MS: u32 = 90_000;

fn fresh<T>(value: T) -> Option<Reading<T>> {
    observed_ago(value, 1000)
}

fn observed_ago<T>(value: T, age_ms: u64) -> Option<Reading<T>> {
    Some(Reading {
        value,
        observed_at_ms: NOW_MS - age_ms,
        max_age_ms: MAX_AGE_MS,
    })
}

/// Every input fresh, every gate open, every cap at 32000 mA, no cable limit.
fn baseline() -> Inputs {
    Inputs {
        now_ms: NOW_MS,
        installer_max_ma: 32000,
        controller_max_ma: fresh(32000),
        cable_cap_ma: fresh(None),
        user: UserLimit {
            permanent_ma: 32000,
            temporary: None,
        },
        link_up: true,
        controller_fault: fresh(false),
        heartbeat_available: true,
        controller_supported: true,
        mode_off: false,
        firmware_update: false,
        session_limit_reached: false,
        waits_for_schedule: false,
        needs_badge: false,
        needs_start: false,
        load_shedding: CapState::Absent,
        solar: CapState::Absent,
    }
}

fn closed_gates(inputs: &Inputs) -> Vec<Gate> {
    resolve(inputs).closed.iter().collect()
}

#[test]
fn baseline_charges_at_32_a() {
    let resolution = resolve(&baseline());
    assert!(resolution.charging_allowed());
    assert_eq!(resolution.target, ControllerTarget::Run { current_a: 32 });
}

#[test]
fn scenario_most_restrictive_cap_wins() {
    let inputs = Inputs {
        cable_cap_ma: fresh(Some(20000)),
        user: UserLimit {
            permanent_ma: 16000,
            temporary: None,
        },
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(resolution.permitted_ma, 16000);
    assert_eq!(resolution.binding, CapSource::User);
}

#[test]
fn scenario_optional_cap_absent() {
    let inputs = Inputs {
        cable_cap_ma: fresh(None),
        user: UserLimit {
            permanent_ma: 16000,
            temporary: None,
        },
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(resolution.permitted_ma, 16000);
    assert_eq!(resolution.cap(CapSource::Cable).state, CapState::Absent);
}

#[test]
fn scenario_invalid_installer_maximum() {
    let inputs = Inputs {
        installer_max_ma: 0,
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert!(!resolution.charging_allowed());
    assert!(resolution.closed.contains(Gate::InstallerConfigInvalid));
    assert_eq!(
        Gate::InstallerConfigInvalid.reason(),
        "installer configuration invalid"
    );
    assert_eq!(resolution.target, ControllerTarget::Pause);
}

#[test]
fn scenario_limited_by_cable() {
    let inputs = Inputs {
        cable_cap_ma: fresh(Some(20000)),
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(resolution.binding, CapSource::Cable);
    assert_eq!(resolution.permitted_ma, 20000);
    assert_eq!(
        resolution.cap(CapSource::Cable).state,
        CapState::Fresh { value_ma: 20000 }
    );
}

#[test]
fn scenario_tie_between_caps() {
    let inputs = Inputs {
        installer_max_ma: 16000,
        user: UserLimit {
            permanent_ma: 16000,
            temporary: None,
        },
        ..baseline()
    };
    let first = resolve(&inputs);
    // Documented tie order: installer before user.
    assert_eq!(first.binding, CapSource::Installer);
    for _ in 0..100 {
        assert_eq!(resolve(&inputs).binding, first.binding);
    }
}

#[test]
fn scenario_mode_off_and_controller_fault_together() {
    let inputs = Inputs {
        mode_off: true,
        controller_fault: fresh(true),
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert!(!resolution.charging_allowed());
    assert_eq!(
        closed_gates(&inputs),
        vec![Gate::ModeOff, Gate::ControllerFault]
    );
    assert_eq!(resolution.controller_fault, FaultStatus::Present);
    assert_eq!(resolution.target, ControllerTarget::Pause);
}

/// Change `m2-ota-not-while-charging`, spec charge-constraints "Firmware update gate".
#[test]
fn scenario_firmware_update_gate() {
    let inputs = Inputs {
        firmware_update: true,
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert!(!resolution.charging_allowed());
    assert_eq!(resolution.target, ControllerTarget::Pause);
    assert_eq!(closed_gates(&inputs), vec![Gate::FirmwareUpdate]);
    assert_eq!(Gate::FirmwareUpdate.reason(), "firmware update");
    // A gate, not a cap: the permitted current is unchanged.
    assert_eq!(resolution.permitted_ma, resolve(&baseline()).permitted_ma);
}

/// Change `m2-session-limits`, spec charge-constraints "Session limit gate".
#[test]
fn scenario_session_limit_gate() {
    let inputs = Inputs {
        session_limit_reached: true,
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert!(!resolution.charging_allowed());
    assert_eq!(resolution.target, ControllerTarget::Pause);
    assert_eq!(closed_gates(&inputs), vec![Gate::SessionLimit]);
    assert_eq!(Gate::SessionLimit.reason(), "session limit reached");
    // A gate, not a cap: the permitted current is unchanged.
    assert_eq!(resolution.permitted_ma, resolve(&baseline()).permitted_ma);
}

/// Change `m2-schedule-boost`, spec charge-constraints "Schedule gate"; who closes it is tested in
/// `charger_schedule.rs`.
#[test]
fn scenario_schedule_gate() {
    let inputs = Inputs {
        waits_for_schedule: true,
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert!(!resolution.charging_allowed());
    assert_eq!(resolution.target, ControllerTarget::Pause);
    assert_eq!(closed_gates(&inputs), vec![Gate::Schedule]);
    assert_eq!(Gate::Schedule.reason(), "waiting for the schedule");
    // A gate, not a cap: the permitted current is unchanged.
    assert_eq!(resolution.permitted_ma, resolve(&baseline()).permitted_ma);
}

/// Change `m4-rfid`, spec charge-constraints "Missing permission"; who opens it is tested in
/// `charger_rfid.rs`.
#[test]
fn scenario_missing_permission() {
    let inputs = Inputs {
        needs_badge: true,
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert!(!resolution.charging_allowed());
    assert_eq!(resolution.target, ControllerTarget::Pause);
    assert_eq!(closed_gates(&inputs), vec![Gate::Rfid]);
    assert_eq!(Gate::Rfid.reason(), "RFID access required");
    assert_eq!(resolution.permitted_ma, resolve(&baseline()).permitted_ma);
}

/// Change `m5-manual-start`, spec charge-constraints; who gives the start is tested in
/// `charger_manual_start.rs`.
#[test]
fn scenario_manual_start_and_load_shedding() {
    let waits = Inputs {
        needs_start: true,
        load_shedding: CapState::Fresh { value_ma: 0 },
        ..baseline()
    };
    assert_eq!(
        closed_gates(&waits),
        vec![Gate::BelowMinimum, Gate::ManualStart]
    );
    assert_eq!(Gate::ManualStart.reason(), "waiting for a manual start");
    let started = Inputs {
        needs_start: false,
        ..waits
    };
    assert_eq!(closed_gates(&started), vec![Gate::BelowMinimum]);
    assert_eq!(resolve(&started).target, ControllerTarget::Pause);
    assert_eq!(resolve(&started).caps, resolve(&waits).caps);
}

#[test]
fn scenario_higher_user_limit_does_not_reopen_a_gate() {
    let off = Inputs {
        mode_off: true,
        user: UserLimit {
            permanent_ma: 10000,
            temporary: None,
        },
        ..baseline()
    };
    let raised = Inputs {
        user: UserLimit {
            permanent_ma: 32000,
            temporary: None,
        },
        ..off
    };
    let resolution = resolve(&raised);
    assert!(!resolution.charging_allowed());
    assert!(resolution.closed.contains(Gate::ModeOff));
    assert_eq!(resolution.target, ControllerTarget::Pause);
}

#[test]
fn scenario_stale_cable_cap() {
    let inputs = Inputs {
        cable_cap_ma: observed_ago(Some(20000), 120_000),
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(
        resolution.cap(CapSource::Cable).state,
        CapState::Stale { value_ma: 6000 }
    );
    assert!(resolution.permitted_ma <= 6000);
}

#[test]
fn scenario_fresh_controller_maximum_does_not_refresh_the_cable_cap() {
    let inputs = Inputs {
        controller_max_ma: observed_ago(32000, 1000),
        cable_cap_ma: observed_ago(Some(20000), 120_000),
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(
        resolution.cap(CapSource::ControllerMax).state,
        CapState::Fresh { value_ma: 32000 }
    );
    assert!(matches!(
        resolution.cap(CapSource::Cable).state,
        CapState::Stale { .. }
    ));
    let stale: Vec<CapSource> = resolution
        .caps
        .iter()
        .filter(|cap| matches!(cap.state, CapState::Stale { .. }))
        .map(|cap| cap.source)
        .collect();
    assert_eq!(stale, vec![CapSource::Cable]);
}

#[test]
fn scenario_stale_fault_state() {
    let inputs = Inputs {
        controller_fault: observed_ago(false, u64::from(MAX_AGE_MS) + 1),
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert!(resolution.closed.contains(Gate::ControllerFault));
    assert_eq!(resolution.controller_fault, FaultStatus::Stale);
    assert_eq!(resolution.target, ControllerTarget::Pause);

    let never_observed = Inputs {
        controller_fault: None,
        ..baseline()
    };
    assert_eq!(
        resolve(&never_observed).controller_fault,
        FaultStatus::Stale
    );
}

#[test]
fn scenario_link_lost_during_charge() {
    let charging = Inputs {
        user: UserLimit {
            permanent_ma: 16000,
            temporary: None,
        },
        ..baseline()
    };
    assert_eq!(resolve(&charging).permitted_ma, 16000);

    let lost = Inputs {
        link_up: false,
        ..charging
    };
    let resolution = resolve(&lost);
    assert_eq!(resolution.permitted_ma, 6000);
    assert_eq!(resolution.binding, CapSource::CommsLoss);
    assert_eq!(
        CapSource::CommsLoss.reason(),
        "controller link lost (heartbeat fallback)"
    );

    // Readings ageing during the outage tie at 6000 mA; comms loss stays the binding reason.
    let lost_and_stale = Inputs {
        controller_max_ma: None,
        cable_cap_ma: None,
        ..lost
    };
    assert_eq!(resolve(&lost_and_stale).binding, CapSource::CommsLoss);
}

#[test]
fn scenario_link_restored() {
    let inputs = Inputs {
        link_up: true,
        cable_cap_ma: fresh(Some(20000)),
        user: UserLimit {
            permanent_ma: 16000,
            temporary: None,
        },
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(resolution.cap(CapSource::CommsLoss).state, CapState::Absent);
    assert_eq!(resolution.permitted_ma, 16000);
}

#[test]
fn scenario_temporary_limit_ends() {
    let user = UserLimit {
        permanent_ma: 32000,
        temporary: Some(TemporaryLimit {
            limit_ma: 10000,
            until_ms: 7_200_000,
        }),
    };
    let inputs = Inputs {
        now_ms: 7_200_000,
        controller_max_ma: Some(Reading {
            value: 32000,
            observed_at_ms: 7_199_000,
            max_age_ms: MAX_AGE_MS,
        }),
        cable_cap_ma: Some(Reading {
            value: None,
            observed_at_ms: 7_199_000,
            max_age_ms: MAX_AGE_MS,
        }),
        controller_fault: Some(Reading {
            value: false,
            observed_at_ms: 7_199_000,
            max_age_ms: MAX_AGE_MS,
        }),
        user,
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(
        resolution.cap(CapSource::User).state,
        CapState::Fresh { value_ma: 32000 }
    );
    let before_end = Inputs {
        now_ms: 7_199_999,
        ..inputs
    };
    assert_eq!(
        resolve(&before_end).cap(CapSource::User).state,
        CapState::Fresh { value_ma: 10000 }
    );
}

#[test]
fn scenario_user_lowers_the_limit_during_charge() {
    let charging = Inputs {
        user: UserLimit {
            permanent_ma: 16000,
            temporary: None,
        },
        ..baseline()
    };
    assert_eq!(resolve(&charging).permitted_ma, 16000);

    let lowered = Inputs {
        user: UserLimit {
            permanent_ma: 10000,
            temporary: None,
        },
        ..charging
    };
    let resolution = resolve(&lowered);
    assert_eq!(resolution.permitted_ma, 10000);
    assert_eq!(resolution.target, ControllerTarget::Run { current_a: 10 });
}

#[test]
fn scenario_rounding_down() {
    let inputs = Inputs {
        user: UserLimit {
            permanent_ma: 15999,
            temporary: None,
        },
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(resolution.permitted_ma, 15999);
    assert_eq!(resolution.target, ControllerTarget::Run { current_a: 15 });
}

#[test]
fn scenario_below_the_j1772_minimum() {
    let inputs = Inputs {
        user: UserLimit {
            permanent_ma: 5999,
            temporary: None,
        },
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(resolution.permitted_ma, 5999);
    assert_eq!(resolution.target, ControllerTarget::Pause);
    assert_eq!(closed_gates(&inputs), vec![Gate::BelowMinimum]);
    assert_eq!(Gate::BelowMinimum.reason(), "below minimum current");
}

#[test]
fn scenario_observation_time_in_the_future() {
    let inputs = Inputs {
        cable_cap_ma: Some(Reading {
            value: Some(20000),
            observed_at_ms: NOW_MS + 5000,
            max_age_ms: MAX_AGE_MS,
        }),
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert_eq!(
        resolution.cap(CapSource::Cable).state,
        CapState::Stale { value_ma: 6000 }
    );
    assert_eq!(resolution.permitted_ma, 6000);
}

#[test]
fn scenario_controller_rebooted() {
    let inputs = Inputs {
        heartbeat_available: false,
        ..baseline()
    };
    let resolution = resolve(&inputs);
    assert!(!resolution.charging_allowed());
    assert_eq!(closed_gates(&inputs), vec![Gate::HeartbeatUnavailable]);
    assert_eq!(Gate::HeartbeatUnavailable.reason(), "heartbeat unavailable");
    assert_eq!(resolution.target, ControllerTarget::Pause);
}

#[test]
fn unsupported_controller_closes_its_gate() {
    let inputs = Inputs {
        controller_supported: false,
        ..baseline()
    };
    assert_eq!(closed_gates(&inputs), vec![Gate::UnsupportedController]);
}

#[test]
fn huge_caps_saturate_target_at_255_a() {
    let inputs = Inputs {
        installer_max_ma: u32::MAX,
        controller_max_ma: fresh(u32::MAX),
        user: UserLimit {
            permanent_ma: u32::MAX,
            temporary: None,
        },
        ..baseline()
    };
    assert_eq!(
        resolve(&inputs).target,
        ControllerTarget::Run { current_a: 255 }
    );
}

/// A stale reading below the 6000 mA safe value keeps its last value, so ageing cannot turn a
/// pause into a 6 A run.
#[test]
fn scenario_ageing_a_reading_below_the_safe_value_does_not_raise() {
    let low = Inputs {
        controller_max_ma: fresh(5000),
        ..baseline()
    };
    assert_eq!(resolve(&low).target, ControllerTarget::Pause);

    let aged = Inputs {
        controller_max_ma: observed_ago(5000, 120_000),
        ..low
    };
    let resolution = resolve(&aged);
    assert_eq!(
        resolution.cap(CapSource::ControllerMax).state,
        CapState::Stale { value_ma: 5000 }
    );
    assert_eq!(resolution.target, ControllerTarget::Pause);
}

/// The user limit at `user_ma` and the load shedding cap at `shedding`.
fn shedding(user_ma: u32, shedding: CapState) -> Inputs {
    Inputs {
        user: UserLimit {
            permanent_ma: user_ma,
            temporary: None,
        },
        load_shedding: shedding,
        ..baseline()
    }
}

#[test]
fn scenario_load_shedding_below_the_user_limit() {
    let resolution = resolve(&shedding(16000, CapState::Fresh { value_ma: 11000 }));
    assert_eq!(resolution.permitted_ma, 11000);
    assert_eq!(resolution.binding, CapSource::LoadShedding);
    assert_eq!(resolution.binding.reason(), "load shedding");
}

#[test]
fn scenario_load_shedding_stop() {
    let inputs = shedding(32000, CapState::Stale { value_ma: 0 });
    let resolution = resolve(&inputs);
    assert_eq!(resolution.target, ControllerTarget::Pause);
    assert_eq!(closed_gates(&inputs), vec![Gate::BelowMinimum]);
    assert_eq!(resolution.binding, CapSource::LoadShedding);
    assert_eq!(resolution.permitted_ma, 0);
}

#[test]
fn scenario_fallback_min_after_a_low_cap() {
    let resolution = resolve(&shedding(32000, CapState::Stale { value_ma: 4000 }));
    assert_eq!(
        resolution.cap(CapSource::LoadShedding).state,
        CapState::Stale { value_ma: 4000 }
    );
    assert_eq!(resolution.target, ControllerTarget::Pause);
}

#[test]
fn scenario_tie_with_the_user_limit() {
    let resolution = resolve(&shedding(16000, CapState::Fresh { value_ma: 16000 }));
    assert_eq!(resolution.binding, CapSource::User);
}

/// The user limit at 16 A with the two power caps.
fn solar(load_shedding: CapState, solar: CapState) -> Inputs {
    Inputs {
        solar,
        ..shedding(16000, load_shedding)
    }
}

#[test]
fn scenario_solar_below_the_user_limit() {
    let resolution = resolve(&solar(
        CapState::Fresh { value_ma: 20000 },
        CapState::Fresh { value_ma: 9000 },
    ));
    assert_eq!(resolution.permitted_ma, 9000);
    assert_eq!(resolution.binding, CapSource::Solar);
    assert_eq!(resolution.binding.reason(), "solar");
}

#[test]
fn scenario_solar_and_load_shedding_tie() {
    let zero = CapState::Fresh { value_ma: 0 };
    let resolution = resolve(&solar(zero, zero));
    assert_eq!(resolution.binding, CapSource::LoadShedding);
}

#[test]
fn scenario_tie_with_the_solar_cap() {
    let six = CapState::Fresh { value_ma: 6000 };
    let resolution = resolve(&solar(six, six));
    assert_eq!(resolution.binding, CapSource::LoadShedding);
    assert_eq!(resolution.permitted_ma, 6000);
}

#[test]
fn a_stale_solar_cap_is_never_above_the_safe_value() {
    let resolution = resolve(&solar(
        CapState::Absent,
        CapState::Stale { value_ma: 16000 },
    ));
    assert_eq!(resolution.permitted_ma, 6000);
    assert_eq!(resolution.binding, CapSource::Solar);
}
