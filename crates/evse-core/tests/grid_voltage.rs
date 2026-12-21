//! Scenarios of `grid-measurement` (change `m2-grid-voltage`, tasks 1.1 and 1.2).

use evse_core::grid::{EffectiveVoltage, VoltageSelector, VoltageSource};
use evse_core::measurement::{PayloadError, RawReading};
use proptest::prelude::*;

const NOMINAL: u32 = 230_000;

fn nominal() -> EffectiveVoltage {
    EffectiveVoltage {
        value_mv: NOMINAL,
        source: VoltageSource::Nominal,
    }
}

fn measured(value_mv: u32, received_at_ms: u64) -> EffectiveVoltage {
    EffectiveVoltage {
        value_mv,
        source: VoltageSource::Measured { received_at_ms },
    }
}

fn live(mv: i32, at: u64) -> Option<RawReading> {
    Some(RawReading::live(Ok(mv), at))
}

#[test]
fn scenario_no_reading_yet() {
    let mut s = VoltageSelector::new();
    assert_eq!(s.effective(NOMINAL), nominal());
    s.observe(0, None);
    assert_eq!(s.effective(NOMINAL), nominal());
}

#[test]
fn scenario_live_reading() {
    let mut s = VoltageSelector::new();
    s.observe(0, live(236_400, 5_000));
    assert_eq!(s.effective(NOMINAL), measured(236_400, 5_000));
}

#[test]
fn scenario_no_expiry() {
    let mut s = VoltageSelector::new();
    s.observe(0, live(236_400, 1_000));
    // Three hours later the broker is gone: nothing is observed any more.
    s.observe(0, None);
    assert_eq!(s.effective(NOMINAL), measured(236_400, 1_000));
}

#[test]
fn scenario_payload_error_after_a_usable_reading() {
    let mut s = VoltageSelector::new();
    s.observe(0, live(236_400, 1_000));
    s.observe(
        0,
        Some(RawReading::live(Err(PayloadError::NotANumber), 2_000)),
    );
    assert_eq!(s.effective(NOMINAL), measured(236_400, 1_000));
}

#[test]
fn scenario_out_of_range_value() {
    let mut s = VoltageSelector::new();
    s.observe(0, live(500_000, 1_000));
    assert_eq!(s.effective(NOMINAL), nominal());
    s.observe(
        0,
        Some(RawReading::live(Err(PayloadError::OutOfRange), 1_500)),
    );
    assert_eq!(s.effective(NOMINAL), nominal());
}

#[test]
fn scenario_retained_replay_ignored() {
    let mut s = VoltageSelector::new();
    s.observe(0, Some(RawReading::retained(Ok(241_000), 1_000)));
    assert_eq!(s.effective(NOMINAL), nominal());
}

#[test]
fn scenario_retained_replay_after_a_live_reading() {
    let mut s = VoltageSelector::new();
    s.observe(0, live(236_400, 2_000));
    s.observe(0, Some(RawReading::retained(Ok(241_000), 3_000)));
    assert_eq!(s.effective(NOMINAL), measured(236_400, 2_000));
}

#[test]
fn scenario_mqtt_settings_changed() {
    let mut s = VoltageSelector::new();
    s.observe(0, live(236_400, 1_000));
    // New settings: the rev moves and the cell was cleared with it.
    s.observe(1, None);
    assert_eq!(s.effective(NOMINAL), nominal());
    s.observe(1, live(238_000, 4_000));
    assert_eq!(s.effective(NOMINAL), measured(238_000, 4_000));
}

#[test]
fn scenario_mqtt_disabled() {
    // Disabling MQTT stores new settings: the rev moves and no reading comes with it.
    let mut s = VoltageSelector::new();
    s.observe(0, live(236_400, 1_000));
    s.observe(1, None);
    assert_eq!(s.effective(NOMINAL), nominal());
}

#[test]
fn scenario_bounds_of_the_range() {
    for (mv, ok) in [
        (79_999, false),
        (80_000, true),
        (480_000, true),
        (480_001, false),
    ] {
        let mut s = VoltageSelector::new();
        s.observe(0, live(mv, 10));
        let want = if ok {
            measured(mv as u32, 10)
        } else {
            nominal()
        };
        assert_eq!(s.effective(NOMINAL), want, "{mv} mV");
    }
    // A negative value is never usable.
    let mut s = VoltageSelector::new();
    s.observe(0, live(-230_000, 10));
    assert_eq!(s.effective(NOMINAL), nominal());
    // The scenario's sequence: 80000, then 480000, then 480001 mV.
    let mut s = VoltageSelector::new();
    s.observe(0, live(80_000, 10));
    assert_eq!(s.effective(NOMINAL), measured(80_000, 10));
    s.observe(0, live(480_000, 20));
    assert_eq!(s.effective(NOMINAL), measured(480_000, 20));
    s.observe(0, live(480_001, 30));
    assert_eq!(s.effective(NOMINAL), measured(480_000, 20));
}

#[test]
fn the_same_message_seen_again_keeps_its_time() {
    let mut s = VoltageSelector::new();
    s.observe(0, live(236_400, 1_000));
    s.observe(0, live(236_400, 1_000));
    assert_eq!(s.effective(NOMINAL), measured(236_400, 1_000));
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Live,
    Retained,
    Error,
    Absent,
}

fn step() -> impl Strategy<Value = (u32, Kind, i32, u64)> {
    (
        0u32..3,
        prop_oneof![
            Just(Kind::Live),
            Just(Kind::Retained),
            Just(Kind::Error),
            Just(Kind::Absent)
        ],
        prop_oneof![
            70_000i32..500_000,
            Just(79_999),
            Just(80_000),
            Just(480_000),
            Just(480_001),
            i32::MIN..i32::MAX
        ],
        // Receive times need not increase: equal and older ones occur.
        0u64..2000,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// The effective voltage is the nominal one, or the value of the newest live in-range
    /// reading seen under the current rev.
    #[test]
    fn property_effective_is_nominal_or_newest_live_in_range(
        steps in proptest::collection::vec(step(), 0..40),
        nominal_mv in 100_000u32..260_000,
    ) {
        let mut s = VoltageSelector::new();
        let mut rev = 0;
        let mut expected: Option<(u32, u64)> = None;
        for (new_rev, kind, value, at) in steps {
            if new_rev != rev {
                rev = new_rev;
                expected = None;
            }
            let reading = match kind {
                Kind::Live => Some(RawReading::live(Ok(value), at)),
                Kind::Retained => Some(RawReading::retained(Ok(value), at)),
                Kind::Error => Some(RawReading::live(Err(PayloadError::NotANumber), at)),
                Kind::Absent => None,
            };
            if matches!(kind, Kind::Live) && (80_000..=480_000).contains(&value) {
                // The newest time wins, a tie takes the later message, an older one is ignored.
                if expected.is_none_or(|(_, prev)| at >= prev) {
                    expected = Some((value as u32, at));
                }
            }
            s.observe(rev, reading);
            let got = s.effective(nominal_mv);
            match expected {
                Some((v, t)) => prop_assert_eq!(got, measured(v, t)),
                None => prop_assert_eq!(
                    got,
                    EffectiveVoltage { value_mv: nominal_mv, source: VoltageSource::Nominal }
                ),
            }
        }
    }
}
