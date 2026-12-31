//! The colour LEDs (change `m4-status-led`), L1: one test per scenario of `status-led` that
//! speaks of a colour, an effect or rest, and the two properties.
use evse_core::board_button::Stage;
use evse_core::charger::{ChargeStatus, PauseCause};
use evse_core::status_led::{
    colour, Colour, Effect, Inputs, Network, Output, Settings, StatusLed, TICK_MS,
};
use proptest::prelude::*;

const PAUSED: ChargeStatus = ChargeStatus::Paused {
    cause: PauseCause::Gate,
};
const FAULT: ChargeStatus = ChargeStatus::Fault { state: 6 };

/// 40 % normal, off at rest after 60 s.
fn inputs(status: ChargeStatus) -> Inputs {
    Inputs {
        status,
        controller_fault: false,
        vehicle: None,
        state_age_ms: 0,
        network: Network::Connected,
        // Off at rest, as most scenarios say.
        settings: Settings {
            rest_brightness_pct: 0,
            ..Settings::DEFAULT
        },
        wake: false,
        recovery: None,
    }
}

fn out(colour: Colour, effect: Effect, brightness_pct: u8) -> Output {
    Output {
        colour,
        effect,
        brightness_pct,
        at_rest: false,
        recovery_tick: 0,
    }
}

fn steady(colour: Colour, brightness_pct: u8) -> Output {
    out(colour, Effect::Steady, brightness_pct)
}

#[test]
fn defaults() {
    let expected = Settings {
        brightness_pct: 40,
        rest_brightness_pct: 5,
        rest_delay_s: 60,
    };
    assert_eq!(Settings::default(), expected);
}

#[test]
fn each_state_has_its_colour() {
    use ChargeStatus::*;
    for (status, expected) in [
        (Unknown, Colour::White),
        (Disconnected, Colour::Green),
        (Connected, Colour::Yellow),
        (Charging, Colour::Teal),
        (PAUSED, Colour::Violet),
        (Disabled, Colour::Violet),
        (FAULT, Colour::Red),
    ] {
        assert_eq!(colour(status, false), expected, "{status:?}");
    }
    // Unknown comes first, then the fault.
    assert_eq!(colour(Unknown, true), Colour::White);
}

#[test]
fn scenario_charge_starts() {
    let mut led = StatusLed::new();
    let before = led.update(0, &inputs(ChargeStatus::Connected));
    assert_eq!(before, steady(Colour::Yellow, 40));
    let after = led.update(TICK_MS, &inputs(ChargeStatus::Charging));
    assert_eq!(after, steady(Colour::Teal, 40));
}

#[test]
fn scenario_controller_link_lost() {
    let mut led = StatusLed::new();
    led.update(0, &inputs(ChargeStatus::Charging));
    let after = led.update(TICK_MS, &inputs(ChargeStatus::Unknown));
    assert_eq!(after, steady(Colour::White, 40));
}

#[test]
fn scenario_control_turn_stalled() {
    let mut led = StatusLed::new();
    let aged = |state_age_ms| Inputs {
        state_age_ms,
        ..inputs(ChargeStatus::Charging)
    };
    assert_eq!(led.update(0, &aged(1_000)).colour, Colour::Teal);
    assert_eq!(led.update(TICK_MS, &aged(1_001)).colour, Colour::White);
    // A stale fault is not shown either.
    let stale_fault = Inputs {
        controller_fault: true,
        ..aged(u64::MAX)
    };
    assert_eq!(led.update(2 * TICK_MS, &stale_fault).colour, Colour::White);
}

#[test]
fn scenario_failed_self_test() {
    use ChargeStatus::*;
    for status in [Disconnected, Connected, Charging, PAUSED, Disabled] {
        assert_eq!(colour(status, true), Colour::Red, "{status:?}");
    }
    let gate = Inputs {
        controller_fault: true,
        ..inputs(PAUSED)
    };
    assert_eq!(StatusLed::new().update(0, &gate), steady(Colour::Red, 40));
}

#[test]
fn scenario_pause_with_a_vehicle() {
    let waiting = StatusLed::new().update(0, &inputs(PAUSED));
    assert_eq!(waiting, steady(Colour::Violet, 40));
}

fn paused(cause: PauseCause, vehicle: Option<bool>) -> Inputs {
    Inputs {
        vehicle,
        ..inputs(ChargeStatus::Paused { cause })
    }
}

#[test]
fn scenario_unplugged_while_the_light_rests() {
    let mut led = StatusLed::new();
    let limit_reached = paused(PauseCause::Gate, Some(true));
    led.update(0, &limit_reached);
    assert_eq!(led.update(100_000, &limit_reached).brightness_pct, 0);
    let unplugged = paused(PauseCause::Gate, Some(false));
    assert_eq!(led.update(100_250, &unplugged), steady(Colour::Violet, 40));
    let free = Inputs {
        vehicle: Some(false),
        ..inputs(ChargeStatus::Disconnected)
    };
    assert_eq!(led.update(110_000, &free), steady(Colour::Green, 40));
    assert_eq!(led.update(170_000, &free).brightness_pct, 0);
}

#[test]
fn scenario_unplugged_in_mode_off() {
    for cause in [PauseCause::ModeOff, PauseCause::UserPause] {
        let mut led = StatusLed::new();
        let plugged = paused(cause, Some(true));
        led.update(0, &plugged);
        assert_eq!(led.update(100_000, &plugged).brightness_pct, 0);
        let unplugged = paused(cause, Some(false));
        let shown = led.update(100_250, &unplugged);
        assert_eq!(shown, steady(Colour::Violet, 40), "{cause:?}");
        // And back, with the same colour again.
        assert_eq!(led.update(200_000, &unplugged).brightness_pct, 0);
        assert_eq!(led.update(200_250, &plugged).brightness_pct, 40);
    }
}

#[test]
fn scenario_presence_lost_for_a_moment() {
    let mut led = StatusLed::new();
    let plugged = paused(PauseCause::Gate, Some(true));
    led.update(0, &plugged);
    assert_eq!(led.update(100_000, &plugged).brightness_pct, 0);
    for t in [100_250, 100_500] {
        let unknown = led.update(t, &paused(PauseCause::Gate, None));
        assert_eq!(
            (unknown.colour, unknown.brightness_pct),
            (Colour::Violet, 0)
        );
    }
    assert_eq!(led.update(100_750, &plugged).brightness_pct, 0);
}

fn on(network: Network, status: ChargeStatus) -> Inputs {
    Inputs {
        network,
        ..inputs(status)
    }
}

#[test]
fn scenario_first_setup() {
    let waiting = on(Network::AccessPoint, ChargeStatus::Disconnected);
    let shown = StatusLed::new().update(0, &waiting);
    assert_eq!(shown, out(Colour::Green, Effect::SlowBlink, 40));
    // 1 s on, 1 s off, from whole ticks.
    let lit: Vec<bool> = (0..16).map(|tick| shown.effect.lit(tick)).collect();
    assert_eq!(lit, [[true; 4], [false; 4], [true; 4], [false; 4]].concat());
    assert_eq!(shown.rgb(0), [0, 102, 0]);
    assert_eq!(shown.rgb(4), [0, 0, 0]);
}

#[test]
fn scenario_joining() {
    let mut led = StatusLed::new();
    let joining = led.update(0, &on(Network::Joining, ChargeStatus::Connected));
    assert_eq!(joining, out(Colour::Yellow, Effect::FastBlink, 40));
    // 250 ms each.
    let lit: Vec<bool> = (0..4).map(|tick| joining.effect.lit(tick)).collect();
    assert_eq!(lit, [true, false, true, false]);
    let joined = led.update(TICK_MS, &on(Network::Connected, ChargeStatus::Connected));
    assert_eq!(joined, steady(Colour::Yellow, 40));
    assert!((0..16).all(|tick| joined.effect.lit(tick)));
}

#[test]
fn scenario_fault_without_a_network() {
    let shown = StatusLed::new().update(0, &on(Network::Joining, FAULT));
    assert_eq!(shown, steady(Colour::Red, 40));
}

#[test]
fn scenario_long_charge() {
    let mut led = StatusLed::new();
    let charging = inputs(ChargeStatus::Charging);
    led.update(5_000, &charging);
    assert_eq!(led.update(64_999, &charging).brightness_pct, 40);
    let rested = led.update(65_000, &charging);
    let expected = Output {
        at_rest: true,
        ..steady(Colour::Teal, 0)
    };
    assert_eq!(rested, expected);
    assert_eq!(rested.rgb(0), [0, 0, 0]);
    assert_eq!(led.update(u64::MAX, &charging).brightness_pct, 0);
    // The next change.
    let next = led.update(u64::MAX, &inputs(ChargeStatus::Connected));
    assert_eq!(next.brightness_pct, 40);
}

#[test]
fn scenario_router_off() {
    let mut led = StatusLed::new();
    led.update(0, &inputs(ChargeStatus::Disconnected));
    for t in (0..8 * 3_600_000u64).step_by(30_000).skip(2) {
        let network = if t % 60_000 == 0 {
            Network::Joining
        } else {
            Network::AccessPoint
        };
        let shown = led.update(t, &on(network, ChargeStatus::Disconnected));
        assert_eq!(shown.brightness_pct, 0, "at {t} ms");
    }
}

#[test]
fn scenario_press_while_resting() {
    let mut led = StatusLed::new();
    let idle = inputs(ChargeStatus::Disconnected);
    led.update(0, &idle);
    assert_eq!(led.update(100_000, &idle).brightness_pct, 0);
    let press = Inputs { wake: true, ..idle };
    assert_eq!(led.update(100_250, &press).brightness_pct, 40);
    assert_eq!(led.update(160_249, &idle).brightness_pct, 40);
    assert_eq!(led.update(160_250, &idle).brightness_pct, 0);
}

#[test]
fn scenario_charger_without_a_button() {
    let mut led = StatusLed::new();
    let idle = inputs(ChargeStatus::Disconnected);
    led.update(0, &idle);
    assert_eq!(led.update(100_000, &idle).brightness_pct, 0);
    // A new state.
    let plugged = inputs(ChargeStatus::Connected);
    assert_eq!(led.update(100_250, &plugged).brightness_pct, 40);
    assert_eq!(led.update(200_000, &plugged).brightness_pct, 0);
    // A warning.
    let warned = Inputs {
        wake: true,
        ..plugged
    };
    assert_eq!(led.update(200_250, &warned).brightness_pct, 40);
}

#[test]
fn a_new_led_setting_wakes() {
    let mut led = StatusLed::new();
    let idle = inputs(ChargeStatus::Disconnected);
    led.update(0, &idle);
    assert_eq!(led.update(100_000, &idle).brightness_pct, 0);
    let delayed = Inputs {
        settings: Settings {
            rest_delay_s: 120,
            ..idle.settings
        },
        ..idle
    };
    assert_eq!(led.update(100_250, &delayed).brightness_pct, 40);
    assert_eq!(led.update(220_249, &delayed).brightness_pct, 40);
    assert_eq!(led.update(220_250, &delayed).brightness_pct, 0);
}

#[test]
fn scenario_badge_at_night() {
    let mut led = StatusLed::new();
    let waiting = inputs(PAUSED);
    led.update(0, &waiting);
    assert_eq!(led.update(100_000, &waiting).brightness_pct, 0);
    // One wake per tap: a badge held there gives no other.
    let tap = Inputs {
        wake: true,
        ..waiting
    };
    assert_eq!(led.update(100_250, &tap), steady(Colour::Violet, 40));
    assert_eq!(led.update(160_249, &waiting).brightness_pct, 40);
    assert_eq!(led.update(160_250, &waiting).brightness_pct, 0);
}

fn set(brightness_pct: u8, rest_brightness_pct: u8, status: ChargeStatus) -> Inputs {
    Inputs {
        settings: Settings {
            brightness_pct,
            rest_brightness_pct,
            rest_delay_s: 60,
        },
        ..inputs(status)
    }
}

#[test]
fn scenario_rest_brighter_than_normal() {
    let mut led = StatusLed::new();
    let idle = set(20, 50, ChargeStatus::Disconnected);
    led.update(0, &idle);
    let rested = led.update(60_000, &idle);
    assert_eq!(rested.brightness_pct, 20);
    // At rest whatever the two brightnesses.
    assert!(rested.at_rest);
}

#[test]
fn scenario_fault_while_resting() {
    let mut led = StatusLed::new();
    let idle = inputs(ChargeStatus::Connected);
    led.update(0, &idle);
    assert_eq!(led.update(70_000, &idle).brightness_pct, 0);
    let fault = inputs(FAULT);
    assert_eq!(led.update(70_250, &fault), steady(Colour::Red, 40));
    // Never at rest in a fault.
    assert_eq!(led.update(3_600_000, &fault), steady(Colour::Red, 40));
    // The delay starts again when the fault ends.
    assert_eq!(led.update(3_600_250, &idle).brightness_pct, 40);
    assert_eq!(led.update(3_660_249, &idle).brightness_pct, 40);
    assert_eq!(led.update(3_660_250, &idle).brightness_pct, 0);
}

#[test]
fn scenario_brightness_0_and_a_fault() {
    let shown = StatusLed::new().update(0, &set(0, 0, FAULT));
    assert_eq!(shown, steady(Colour::Red, 10));
    assert_eq!(shown.rgb(0), [25, 0, 0]);
}

#[test]
fn scenario_brightness_0_at_start() {
    let shown = StatusLed::new().update(0, &set(0, 100, ChargeStatus::Unknown));
    assert_eq!(shown.brightness_pct, 0);
    assert_eq!(shown.rgb(0), [0, 0, 0]);
}

#[test]
fn values_above_100_percent_are_100() {
    let shown = StatusLed::new().update(0, &set(255, 255, ChargeStatus::Unknown));
    assert_eq!(shown.brightness_pct, 100);
    assert_eq!(shown.rgb(0), [255, 255, 255]);
}

// ---- recovery stages (change `m4-physical-recovery`, design D4) ------------------------

/// The ticks of one cycle of 2 s on which the light is on, from the first update given.
fn flashes(led: &mut StatusLed, from_tick: u32, inputs: &Inputs) -> Vec<u32> {
    (0..8)
        .filter(|i| {
            let tick = from_tick + i;
            let shown = led.update(u64::from(tick) * TICK_MS, inputs);
            shown.rgb(tick) != [0, 0, 0]
        })
        .collect()
}

fn holding(status: ChargeStatus, stage: Stage) -> Inputs {
    Inputs {
        recovery: Some(stage),
        ..inputs(status)
    }
}

#[test]
fn scenario_physical_recovery_feedback() {
    let mut led = StatusLed::new();
    // Over a blinking network, and starting on an odd tick: the cycle is the stage's own.
    let joining = |stage| Inputs {
        network: Network::Joining,
        ..holding(ChargeStatus::Disconnected, stage)
    };
    led.update(0, &inputs(ChargeStatus::Disconnected));
    assert_eq!(flashes(&mut led, 3, &joining(Stage::Access)), [0]);
    assert_eq!(flashes(&mut led, 11, &joining(Stage::Access)), [0]);
    // A new stage in the middle of a cycle starts its own.
    led.update(19 * TICK_MS, &joining(Stage::Access));
    assert_eq!(flashes(&mut led, 20, &joining(Stage::Reset)), [0, 2]);
    assert_eq!(flashes(&mut led, 28, &joining(Stage::Confirm)), [0, 2, 4]);
    let shown = led.update(36 * TICK_MS, &joining(Stage::Confirm));
    assert_eq!(shown.colour, Colour::Green);
    assert_eq!(shown.brightness_pct, 40);
    // The end of the gesture gives the network its effect back.
    let after = led.update(37 * TICK_MS, &inputs(ChargeStatus::Disconnected));
    assert_eq!(after.effect, Effect::Steady);
}

#[test]
fn a_fault_hides_the_recovery_stage() {
    let mut led = StatusLed::new();
    for stage in [Stage::Access, Stage::Reset, Stage::Confirm] {
        let shown = led.update(0, &holding(FAULT, stage));
        assert_eq!(shown, steady(Colour::Red, 40), "{stage:?}");
    }
}

#[test]
fn scenario_reset_confirmation_at_night() {
    let mut led = StatusLed::new();
    let idle = inputs(ChargeStatus::Disconnected);
    led.update(0, &idle);
    assert!(led.update(60_000, &idle).at_rest);
    let held = holding(ChargeStatus::Disconnected, Stage::Confirm);
    assert_eq!(led.update(60_250, &held).brightness_pct, 40);
    // Longer than the delay: the stage keeps the light up.
    assert_eq!(led.update(200_000, &held).brightness_pct, 40);
    assert_eq!(led.update(259_999, &idle).brightness_pct, 40);
    assert!(led.update(260_000, &idle).at_rest);
}

#[test]
fn zero_brightness_shows_no_stage() {
    let mut inputs = holding(ChargeStatus::Disconnected, Stage::Confirm);
    inputs.settings.brightness_pct = 0;
    assert_eq!(StatusLed::new().update(0, &inputs).rgb(0), [0, 0, 0]);
}

fn any_status() -> impl Strategy<Value = ChargeStatus> {
    prop_oneof![
        Just(ChargeStatus::Unknown),
        Just(ChargeStatus::Disconnected),
        Just(ChargeStatus::Connected),
        Just(ChargeStatus::Charging),
        Just(PAUSED),
        Just(ChargeStatus::Disabled),
        any::<u8>().prop_map(|state| ChargeStatus::Fault { state }),
    ]
}

fn any_network() -> impl Strategy<Value = Network> {
    prop_oneof![
        Just(Network::Connected),
        Just(Network::AccessPoint),
        Just(Network::Joining),
    ]
}

fn any_settings() -> impl Strategy<Value = Settings> {
    // Short delays for the most part, so that the steps below pass them.
    let delay = prop_oneof![9 => 0..=120u16, 1 => any::<u16>()];
    (any::<u8>(), any::<u8>(), delay).prop_map(|(a, b, c)| Settings {
        brightness_pct: a,
        rest_brightness_pct: b,
        rest_delay_s: c,
    })
}

fn any_inputs() -> impl Strategy<Value = Inputs> {
    let age = prop_oneof![9 => 0..=1_000u64, 1 => any::<u64>()];
    let stage = prop_oneof![
        Just(Stage::Access),
        Just(Stage::Reset),
        Just(Stage::Confirm),
    ];
    let flags = (
        any::<bool>(),
        any::<bool>(),
        any::<Option<bool>>(),
        prop::option::weighted(0.2, stage),
    );
    (any_status(), flags, age, any_network(), any_settings()).prop_map(
        |(status, (controller_fault, wake, vehicle, recovery), state_age_ms, network, settings)| {
            Inputs {
                status,
                controller_fault,
                vehicle,
                state_age_ms,
                network,
                settings,
                wake,
                recovery,
            }
        },
    )
}

/// What a quiet step keeps or changes: nothing that wakes the light.
fn any_step() -> impl Strategy<Value = (u64, Option<Inputs>, Network)> {
    let dt = prop_oneof![4 => 0..100_000u64, 1 => any::<u64>()];
    (dt, prop::option::weighted(0.3, any_inputs()), any_network())
}

proptest! {
    /// During a fault the light is steady red at 10 % or more, whatever came before and whatever
    /// the network, the settings, the wake and the time.
    #[test]
    fn a_fault_is_steady_red(
        before in prop::collection::vec((any::<u64>(), any_inputs()), 0..6),
        now in any::<u64>(),
        fault in any_inputs(),
        gate in any::<bool>(),
        state in any::<u8>(),
        tick in any::<u32>(),
    ) {
        let mut led = StatusLed::new();
        for (t, i) in &before {
            led.update(*t, i);
        }
        let status = match fault.status {
            ChargeStatus::Unknown => ChargeStatus::Fault { state },
            other if gate => other,
            _ => ChargeStatus::Fault { state },
        };
        let shown = led.update(now, &Inputs {
            status,
            controller_fault: gate,
            state_age_ms: fault.state_age_ms.min(1_000),
            ..fault
        });
        prop_assert_eq!(shown.colour, Colour::Red);
        prop_assert_eq!(shown.effect, Effect::Steady);
        prop_assert!(shown.brightness_pct >= 10);
        prop_assert!(shown.rgb(tick)[0] >= 25);
    }

    /// Without a new colour, a move of the plug, a wake, a new setting or a fault, the light is at the rest brightness
    /// once the delay has passed, and at the normal one before; the network has no say.
    #[test]
    fn the_light_rests_after_the_delay(
        first in any_inputs(),
        start in any::<u64>(),
        steps in prop::collection::vec(any_step(), 1..30),
    ) {
        let mut led = StatusLed::new();
        let mut now = start;
        let mut inputs = first;
        let mut since = now;
        let mut last = (led.update(now, &inputs).colour, inputs.settings);
        let known = |i: &Inputs| i.vehicle.filter(|_| i.state_age_ms <= 1_000);
        let mut plug = known(&inputs);
        for (dt, change, network) in steps {
            now = now.saturating_add(dt);
            inputs = change.unwrap_or(Inputs { wake: false, ..inputs });
            inputs.network = network;
            let shown = led.update(now, &inputs);
            let fault = shown.colour == Colour::Red;
            let new_plug = known(&inputs).or(plug);
            let moved = plug.is_some() && new_plug != plug;
            plug = new_plug;
            if inputs.wake || inputs.recovery.is_some() || fault || moved || last != (shown.colour, inputs.settings) {
                since = now;
            }
            last = (shown.colour, inputs.settings);
            let normal = inputs.settings.brightness_pct.min(100);
            let passed = now - since >= u64::from(inputs.settings.rest_delay_s) * 1_000;
            let expected = if fault {
                normal.max(10)
            } else if passed {
                inputs.settings.rest_brightness_pct.min(normal)
            } else {
                normal
            };
            prop_assert_eq!(shown.brightness_pct, expected);
        }
    }
}
