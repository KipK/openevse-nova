//! Resolver invariants (spec `charge-constraints` "Resolver invariants", design D12).

use evse_core::constraints::{
    resolve, CapSource, CapState, ControllerTarget, Gate, Inputs, Reading, Resolution,
    TemporaryLimit, UserLimit, COMMS_LOSS_CAP_MA, MIN_CHARGE_MA, SAFE_CAP_MA,
};
use proptest::prelude::*;

const CASES: u32 = 10_000;

fn current_ma() -> impl Strategy<Value = u32> {
    prop_oneof![
        Just(0u32),
        Just(u32::MAX),
        Just(MIN_CHARGE_MA - 1),
        Just(MIN_CHARGE_MA),
        0u32..80_000,
        any::<u32>(),
    ]
}

fn now_ms() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(0u64),
        Just(u64::MAX),
        u64::MAX - 200_000..=u64::MAX,
        0u64..10_000_000,
        any::<u64>(),
    ]
}

/// Observation time relative to `now_ms`: in the past by an offset, in the future, or anywhere.
#[derive(Debug, Clone, Copy)]
enum When {
    Ago(u64),
    Ahead(u64),
    Absolute(u64),
}

fn when() -> impl Strategy<Value = When> {
    prop_oneof![
        (0u64..200_000).prop_map(When::Ago),
        (1u64..10_000).prop_map(When::Ahead),
        any::<u64>().prop_map(When::Absolute),
    ]
}

fn max_age_ms() -> impl Strategy<Value = u32> {
    prop_oneof![Just(0u32), Just(u32::MAX), 0u32..200_000]
}

fn place(now_ms: u64, when: When) -> u64 {
    match when {
        When::Ago(age) => now_ms.saturating_sub(age),
        When::Ahead(ahead) => now_ms.saturating_add(ahead),
        When::Absolute(at) => at,
    }
}

fn reading<T: core::fmt::Debug + Clone>(
    value: impl Strategy<Value = T>,
) -> impl Strategy<Value = Option<(T, When, u32)>> {
    proptest::option::weighted(0.9, (value, when(), max_age_ms()))
}

fn to_reading<T>(now_ms: u64, (value, when, max_age_ms): (T, When, u32)) -> Reading<T> {
    Reading {
        value,
        observed_at_ms: place(now_ms, when),
        max_age_ms,
    }
}

fn user_limit() -> impl Strategy<Value = UserLimit> {
    (current_ma(), proptest::option::of((current_ma(), now_ms()))).prop_map(
        |(permanent_ma, temporary)| UserLimit {
            permanent_ma,
            temporary: temporary.map(|(limit_ma, until_ms)| TemporaryLimit { limit_ma, until_ms }),
        },
    )
}

fn shedding_cap() -> impl Strategy<Value = CapState> {
    prop_oneof![
        Just(CapState::Absent),
        current_ma().prop_map(|value_ma| CapState::Fresh { value_ma }),
        current_ma().prop_map(|value_ma| CapState::Stale { value_ma }),
    ]
}

prop_compose! {
    fn inputs()(
        now_ms in now_ms(),
        installer_max_ma in current_ma(),
        controller_max in reading(current_ma()),
        cable in reading(proptest::option::of(current_ma())),
        user in user_limit(),
        link_up in any::<bool>(),
        fault in reading(any::<bool>()),
        heartbeat_available in any::<bool>(),
        controller_supported in any::<bool>(),
        mode_off in any::<bool>(),
        firmware_update in any::<bool>(),
        session_limit_reached in any::<bool>(),
        waits_for_schedule in any::<bool>(),
        (needs_badge, needs_start) in any::<(bool, bool)>(),
        load_shedding in shedding_cap(),
        solar in shedding_cap(),
    ) -> Inputs {
        Inputs {
            now_ms,
            installer_max_ma,
            controller_max_ma: controller_max.map(|raw| to_reading(now_ms, raw)),
            cable_cap_ma: cable.map(|raw| to_reading(now_ms, raw)),
            user,
            link_up,
            controller_fault: fault.map(|raw| to_reading(now_ms, raw)),
            heartbeat_available,
            controller_supported,
            mode_off,
            firmware_update,
            session_limit_reached,
            waits_for_schedule,
            needs_badge,
            needs_start,
            load_shedding,
            solar,
        }
    }
}

/// Total order on what the controller is allowed to deliver: pause < run at fewer amps.
fn target_rank(resolution: &Resolution) -> u16 {
    match resolution.target {
        ControllerTarget::Pause => 0,
        ControllerTarget::Run { current_a } => u16::from(current_a),
    }
}

/// `after` neither permits more current nor lets the controller deliver more than `before`.
fn not_raised(before: &Inputs, after: &Inputs) -> Result<(), TestCaseError> {
    let before = resolve(before);
    let after = resolve(after);
    prop_assert!(
        after.permitted_ma <= before.permitted_ma,
        "permitted raised: {:?} -> {:?}",
        before,
        after
    );
    prop_assert!(
        target_rank(&after) <= target_rank(&before),
        "target raised: {:?} -> {:?}",
        before,
        after
    );
    Ok(())
}

/// A reading that is stale at `now_ms` with the same value.
fn make_stale<T>(reading: Reading<T>, now_ms: u64) -> Reading<T> {
    // At u64::MAX nothing is in the future; observed at 0 with max age 0 is stale instead.
    let observed_at_ms = now_ms.checked_add(1).unwrap_or_default();
    Reading {
        value: reading.value,
        observed_at_ms,
        max_age_ms: 0,
    }
}

/// Freshness computed here from the inputs, independently of `Reading::is_fresh`: observed
/// at or before `now_ms` and at most `max_age_ms` ago.
fn fresh<T>(r: &Reading<T>, now_ms: u64) -> bool {
    r.observed_at_ms <= now_ms && now_ms - r.observed_at_ms <= u64::from(r.max_age_ms)
}

/// Upper bound of a measured cap from the inputs alone (review R2): a fresh value v bounds
/// the permitted current by v; a stale one by min(6000, last); none observed by 6000.
fn measured_bound(r: Option<Reading<u32>>, now_ms: u64) -> u32 {
    match r {
        Some(r) if fresh(&r, now_ms) => r.value,
        Some(r) => r.value.min(SAFE_CAP_MA),
        None => SAFE_CAP_MA,
    }
}

/// Same for the cable: a fresh "no cable limit" bounds nothing.
fn cable_bound(r: Option<Reading<Option<u32>>>, now_ms: u64) -> u32 {
    match r {
        Some(r) if fresh(&r, now_ms) => r.value.unwrap_or(u32::MAX),
        Some(r) => r.value.map_or(SAFE_CAP_MA, |v| v.min(SAFE_CAP_MA)),
        None => SAFE_CAP_MA,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(CASES))]

    #[test]
    fn scenario_arbitrary_inputs(inputs in inputs()) {
        let resolution = resolve(&inputs);
        let now_ms = inputs.now_ms;

        // Oracles from the inputs, not from `resolution.caps` (code under test).
        prop_assert!(
            resolution.permitted_ma <= measured_bound(inputs.controller_max_ma, now_ms),
            "controller maximum: {:?} {:?}", inputs, resolution
        );
        prop_assert!(
            resolution.permitted_ma <= cable_bound(inputs.cable_cap_ma, now_ms),
            "cable: {:?} {:?}", inputs, resolution
        );

        let shedding_bound = match inputs.load_shedding {
            CapState::Fresh { value_ma } => value_ma,
            CapState::Stale { value_ma } => value_ma.min(SAFE_CAP_MA),
            CapState::Absent => u32::MAX,
        };
        prop_assert!(
            resolution.permitted_ma <= shedding_bound,
            "load shedding: {:?} {:?}", inputs, resolution
        );

        let solar_bound = match inputs.solar {
            CapState::Fresh { value_ma } => value_ma,
            CapState::Stale { value_ma } => value_ma.min(SAFE_CAP_MA),
            CapState::Absent => u32::MAX,
        };
        prop_assert!(
            resolution.permitted_ma <= solar_bound,
            "solar: {:?} {:?}", inputs, resolution
        );

        // Permitted <= every active cap (stale caps carry their safe value).
        for cap in resolution.caps {
            if let Some(value_ma) = cap.state.value_ma() {
                prop_assert!(resolution.permitted_ma <= value_ma, "{:?}", resolution);
            }
            if let CapState::Stale { value_ma } = cap.state {
                prop_assert!(value_ma <= SAFE_CAP_MA);
            }
        }
        prop_assert!(resolution.permitted_ma <= inputs.installer_max_ma);
        prop_assert!(resolution.permitted_ma <= inputs.user.effective_ma(inputs.now_ms));

        // Permitted = binding cap value.
        prop_assert_eq!(
            resolution.cap(resolution.binding).state.value_ma(),
            Some(resolution.permitted_ma)
        );

        // Ties resolved by enum order: no earlier source has the same value.
        for cap in resolution.caps {
            if cap.source < resolution.binding {
                prop_assert_ne!(cap.state.value_ma(), Some(resolution.permitted_ma));
            }
        }

        if !inputs.link_up {
            prop_assert!(resolution.permitted_ma <= COMMS_LOSS_CAP_MA);
        }

        match resolution.target {
            ControllerTarget::Run { current_a } => {
                prop_assert!(current_a >= 6);
                prop_assert!(u32::from(current_a) * 1000 <= resolution.permitted_ma);
                prop_assert!(resolution.charging_allowed());
            }
            ControllerTarget::Pause => prop_assert!(!resolution.charging_allowed()),
        }
        if !resolution.closed.is_empty() {
            prop_assert_eq!(resolution.target, ControllerTarget::Pause);
        }
    }

    #[test]
    fn future_reading_is_stale(inputs in inputs(), ahead in 1u64..1_000_000, max_age_ms in max_age_ms()) {
        let now_ms = inputs.now_ms.min(u64::MAX - 1);
        let observed_at_ms = now_ms.saturating_add(ahead);
        let future = Inputs {
            controller_max_ma: Some(Reading { value: 32000, observed_at_ms, max_age_ms }),
            cable_cap_ma: Some(Reading { value: Some(20000), observed_at_ms, max_age_ms }),
            now_ms,
            ..inputs
        };
        let resolution = resolve(&future);
        let cable_stale = matches!(resolution.cap(CapSource::Cable).state, CapState::Stale { .. });
        let max_stale =
            matches!(resolution.cap(CapSource::ControllerMax).state, CapState::Stale { .. });
        prop_assert!(cable_stale && max_stale, "{:?}", resolution);
    }

    #[test]
    fn lowering_a_cap_never_raises(inputs in inputs(), factor in 0u32..=1000) {
        let lower = |value: u32| (u64::from(value) * u64::from(factor) / 1000) as u32;
        not_raised(&inputs, &Inputs { installer_max_ma: lower(inputs.installer_max_ma), ..inputs })?;
        not_raised(&inputs, &Inputs {
            user: UserLimit { permanent_ma: lower(inputs.user.permanent_ma), ..inputs.user },
            ..inputs
        })?;
        if let Some(temporary) = inputs.user.temporary {
            not_raised(&inputs, &Inputs {
                user: UserLimit {
                    temporary: Some(TemporaryLimit { limit_ma: lower(temporary.limit_ma), ..temporary }),
                    ..inputs.user
                },
                ..inputs
            })?;
        }
        let shedding = match inputs.load_shedding {
            CapState::Fresh { value_ma } => CapState::Fresh { value_ma: lower(value_ma) },
            CapState::Stale { value_ma } => CapState::Stale { value_ma: lower(value_ma) },
            CapState::Absent => CapState::Absent,
        };
        not_raised(&inputs, &Inputs { load_shedding: shedding, ..inputs })?;
        let solar = match inputs.solar {
            CapState::Fresh { value_ma } => CapState::Fresh { value_ma: lower(value_ma) },
            CapState::Stale { value_ma } => CapState::Stale { value_ma: lower(value_ma) },
            CapState::Absent => CapState::Absent,
        };
        not_raised(&inputs, &Inputs { solar, ..inputs })?;
        if let Some(reading) = inputs.controller_max_ma {
            not_raised(&inputs, &Inputs {
                controller_max_ma: Some(Reading { value: lower(reading.value), ..reading }),
                ..inputs
            })?;
        }
        if let Some(reading) = inputs.cable_cap_ma {
            if let Some(value) = reading.value {
                not_raised(&inputs, &Inputs {
                    cable_cap_ma: Some(Reading { value: Some(lower(value)), ..reading }),
                    ..inputs
                })?;
            }
        }
    }

    /// Min-combination: an extra active cap (cable limit reported, link lost) never raises.
    #[test]
    fn adding_an_optional_cap_never_raises(inputs in inputs(), cable_ma in current_ma()) {
        if inputs.load_shedding == CapState::Absent {
            not_raised(&inputs, &Inputs {
                load_shedding: CapState::Fresh { value_ma: cable_ma },
                ..inputs
            })?;
        }
        if inputs.solar == CapState::Absent {
            not_raised(&inputs, &Inputs {
                solar: CapState::Fresh { value_ma: cable_ma },
                ..inputs
            })?;
        }
        not_raised(&inputs, &Inputs { link_up: false, ..inputs })?;
        if let Some(reading) = inputs.cable_cap_ma {
            if reading.value.is_none() {
                not_raised(&inputs, &Inputs {
                    cable_cap_ma: Some(Reading { value: Some(cable_ma), ..reading }),
                    ..inputs
                })?;
            }
        }
    }

    #[test]
    fn ageing_a_reading_never_raises(inputs in inputs()) {
        let now_ms = inputs.now_ms;
        if let CapState::Fresh { value_ma } = inputs.load_shedding {
            not_raised(&inputs, &Inputs {
                load_shedding: CapState::Stale { value_ma },
                ..inputs
            })?;
        }
        if let CapState::Fresh { value_ma } = inputs.solar {
            not_raised(&inputs, &Inputs {
                solar: CapState::Stale { value_ma },
                ..inputs
            })?;
        }
        if let Some(reading) = inputs.controller_max_ma {
            not_raised(&inputs, &Inputs {
                controller_max_ma: Some(make_stale(reading, now_ms)),
                ..inputs
            })?;
        }
        if let Some(reading) = inputs.cable_cap_ma {
            not_raised(&inputs, &Inputs {
                cable_cap_ma: Some(make_stale(reading, now_ms)),
                ..inputs
            })?;
        }
        if let Some(reading) = inputs.controller_fault {
            not_raised(&inputs, &Inputs {
                controller_fault: Some(make_stale(reading, now_ms)),
                ..inputs
            })?;
        }
    }

    #[test]
    fn closing_a_gate_never_raises(inputs in inputs()) {
        not_raised(&inputs, &Inputs { mode_off: true, ..inputs })?;
        not_raised(&inputs, &Inputs { heartbeat_available: false, ..inputs })?;
        not_raised(&inputs, &Inputs { controller_supported: false, ..inputs })?;
        not_raised(&inputs, &Inputs { firmware_update: true, ..inputs })?;
        not_raised(&inputs, &Inputs { session_limit_reached: true, ..inputs })?;
        not_raised(&inputs, &Inputs { waits_for_schedule: true, ..inputs })?;
        not_raised(&inputs, &Inputs { needs_badge: true, ..inputs })?;
        not_raised(&inputs, &Inputs { needs_start: true, ..inputs })?;
        if let Some(reading) = inputs.controller_fault {
            not_raised(&inputs, &Inputs {
                controller_fault: Some(Reading { value: true, ..reading }),
                ..inputs
            })?;
        }
    }

    /// Change `m2-ota-not-while-charging` I9: the update hold changes only its own gate,
    /// never a cap or another gate.
    #[test]
    fn firmware_update_hold_changes_only_its_gate(inputs in inputs()) {
        let held = resolve(&Inputs { firmware_update: true, ..inputs });
        let free = resolve(&Inputs { firmware_update: false, ..inputs });
        prop_assert_eq!(held.permitted_ma, free.permitted_ma);
        prop_assert_eq!(held.caps, free.caps);
        prop_assert!(held.closed.contains(Gate::FirmwareUpdate));
        prop_assert!(!free.closed.contains(Gate::FirmwareUpdate));
        for gate in Gate::ALL.into_iter().filter(|g| *g != Gate::FirmwareUpdate) {
            prop_assert_eq!(held.closed.contains(gate), free.closed.contains(gate));
        }
        prop_assert_eq!(held.target, ControllerTarget::Pause);
    }

    /// Change `m2-session-limits` INV1: the session limit changes only its own gate, never a cap
    /// or another gate.
    #[test]
    fn session_limit_changes_only_its_gate(inputs in inputs()) {
        let reached = resolve(&Inputs { session_limit_reached: true, ..inputs });
        let free = resolve(&Inputs { session_limit_reached: false, ..inputs });
        prop_assert_eq!(reached.permitted_ma, free.permitted_ma);
        prop_assert_eq!(reached.binding, free.binding);
        prop_assert_eq!(reached.caps, free.caps);
        prop_assert!(reached.closed.contains(Gate::SessionLimit));
        prop_assert!(!free.closed.contains(Gate::SessionLimit));
        for gate in Gate::ALL.into_iter().filter(|g| *g != Gate::SessionLimit) {
            prop_assert_eq!(reached.closed.contains(gate), free.closed.contains(gate));
        }
        prop_assert_eq!(reached.target, ControllerTarget::Pause);
    }

    /// Change `m2-schedule-boost`: waiting for the schedule changes only its own gate, never a cap
    /// or another gate.
    #[test]
    fn schedule_changes_only_its_gate(inputs in inputs()) {
        let waits = resolve(&Inputs { waits_for_schedule: true, ..inputs });
        let free = resolve(&Inputs { waits_for_schedule: false, ..inputs });
        prop_assert_eq!(waits.permitted_ma, free.permitted_ma);
        prop_assert_eq!(waits.binding, free.binding);
        prop_assert_eq!(waits.caps, free.caps);
        prop_assert!(waits.closed.contains(Gate::Schedule));
        prop_assert!(!free.closed.contains(Gate::Schedule));
        for gate in Gate::ALL.into_iter().filter(|g| *g != Gate::Schedule) {
            prop_assert_eq!(waits.closed.contains(gate), free.closed.contains(gate));
        }
        prop_assert_eq!(waits.target, ControllerTarget::Pause);
    }

    /// Change `m4-rfid`: the need for a badge changes only its own gate, never a cap or another gate.
    #[test]
    fn a_needed_badge_changes_only_its_gate(inputs in inputs()) {
        let needed = resolve(&Inputs { needs_badge: true, ..inputs });
        let free = resolve(&Inputs { needs_badge: false, ..inputs });
        prop_assert_eq!(needed.permitted_ma, free.permitted_ma);
        prop_assert_eq!(needed.binding, free.binding);
        prop_assert_eq!(needed.caps, free.caps);
        prop_assert!(needed.closed.contains(Gate::Rfid));
        prop_assert!(!free.closed.contains(Gate::Rfid));
        for gate in Gate::ALL.into_iter().filter(|g| *g != Gate::Rfid) {
            prop_assert_eq!(needed.closed.contains(gate), free.closed.contains(gate));
        }
        prop_assert_eq!(needed.target, ControllerTarget::Pause);
    }

    /// Change `m5-manual-start`: the need for a start changes only its own gate, never a cap or another gate.
    #[test]
    fn a_needed_start_changes_only_its_gate(inputs in inputs()) {
        let needed = resolve(&Inputs { needs_start: true, ..inputs });
        let free = resolve(&Inputs { needs_start: false, ..inputs });
        prop_assert_eq!(needed.permitted_ma, free.permitted_ma);
        prop_assert_eq!(needed.binding, free.binding);
        prop_assert_eq!(needed.caps, free.caps);
        prop_assert!(needed.closed.contains(Gate::ManualStart));
        prop_assert!(!free.closed.contains(Gate::ManualStart));
        for gate in Gate::ALL.into_iter().filter(|g| *g != Gate::ManualStart) {
            prop_assert_eq!(needed.closed.contains(gate), free.closed.contains(gate));
        }
        prop_assert_eq!(needed.target, ControllerTarget::Pause);
    }
}
