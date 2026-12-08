//! Controller variant table (design D10).
//!
//! Source-level evidence, read-only in `../open_evse` (GPL-3, cited, not copied):
//! - v9 = `master` HEAD `843596c`; v8.2 = tag commit `5a2cf42`.
//! - `$GE` prints `GetCurrentCapacity()` and `GetFlags()` as `%d %04x`
//!   (`rapi_proc.cpp` v9 l.744-750, v8.2 l.682-688).
//! - ECF flag defines: `J1772EvseController.h` v9 l.77-92, v8.2 l.74-88.
//! - `$FF` letters: `rapi_proc.cpp` `case 'F'` v9 l.312-369, v8.2 l.301-338. Every letter
//!   except D, E and V sits under a compile-time `#ifdef`, so a letter listed here may still
//!   be answered `$NK` by a given build: that is a final rejection, never retried.
//!
//! L3 pending (tasks 7.x): none of these entries is bench-verified yet.
use crate::command::Feature;
use crate::typed::{Suffix, Variant};

/// Controller firmware generation the table knows about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// v8.2 (`.T2` EmonEVSE and others).
    V8,
    /// v9.0.
    V9,
}

impl Family {
    /// `None` for unknown or untested versions: flags are not interpreted and no `$FF`
    /// is sent, but reads, heartbeat and current control still run (D10).
    pub fn of(variant: &Variant) -> Option<Family> {
        match variant {
            Variant::Known {
                generation: 8,
                tested: true,
                ..
            } => Some(Family::V8),
            Variant::Known {
                generation: 9,
                tested: true,
                ..
            } => Some(Family::V9),
            _ => None,
        }
    }
}

/// Bit 0x0040 is the one bit whose meaning changed between generations.
/// v8.2 `ECF_AUTO_START_DISABLED` (h l.81); v9 `ECF_PP_AUTO_AMPACITY` (h l.83).
const FLAG_0040: u16 = 0x0040;

/// v8.2 only: bit 0x0040 = auto-start disabled. `None` on v9 (the bit means PP there).
pub fn auto_start_disabled(family: Family, flags: u16) -> Option<bool> {
    (family == Family::V8).then_some(flags & FLAG_0040 != 0)
}

/// Whether the controller clamps `$GC` field 4 to the PP cable rating in states B/C.
/// - v8.2: compiled in only for the `.T2` build (`platformio.ini` `[env:emonevse]`
///   l.101-106), without a runtime flag (`J1772EvseController.cpp` l.614-621).
/// - v9: compiled in, runtime flag 0x0040 (`J1772EvseController.cpp` l.808-815,
///   `EnablePPAutoAmpacity` h l.381-388).
/// - Unknown: assumed not active (D10); a wrong guess only changes a label (D11).
pub fn pp_auto_ampacity_active(variant: &Variant, flags: u16) -> bool {
    match (Family::of(variant), variant) {
        (
            Some(Family::V8),
            Variant::Known {
                suffix: Suffix::T2, ..
            },
        ) => true,
        (Some(Family::V9), _) => flags & FLAG_0040 != 0,
        _ => false,
    }
}

/// Controller safety checks that `$GE` can show disabled (spec "Disabled safety checks
/// are reported"). Nova only warns (owner decision Q2), never changes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SafetyCheck {
    Diode,
    Vent,
    Ground,
    StuckRelay,
    GfiSelfTest,
    Temperature,
    /// v9 only.
    OverCurrent,
    /// v9 only. Disabled means the controller charges at its EEPROM maximum right after
    /// a reboot, before Nova re-applies its target (design D8).
    BootLock,
}

/// One row of the feature table: `$FF` letter is in the codec, the rest is here.
struct FeatureRow {
    feature: Feature,
    /// `$GE` flag bit.
    bit: u16,
    /// True when a set bit means "disabled" (`ECF_*_DISABLED`), false for `ECF_PP_*`.
    inverted: bool,
    on_v8: bool,
    safety: Option<SafetyCheck>,
}

const fn row(
    feature: Feature,
    bit: u16,
    inverted: bool,
    on_v8: bool,
    safety: Option<SafetyCheck>,
) -> FeatureRow {
    FeatureRow {
        feature,
        bit,
        inverted,
        on_v8,
        safety,
    }
}

/// `$FF` letter → `$GE` bit, per generation. Citations: v9 h line / v9 `rapi_proc.cpp`
/// line; v8.2 h line / v8.2 `rapi_proc.cpp` line.
const FEATURES: [FeatureRow; 11] = [
    // B: ECF_BUTTON_DISABLED 0x8000 (v9 h l.91 / rapi l.319, `#ifdef BTN_MENU`;
    // v8.2 h l.87 / rapi l.308).
    row(Feature::ButtonEnable, 0x8000, true, true, None),
    // D: ECF_DIODE_CHK_DISABLED 0x0002 (v9 h l.78 / rapi l.323; v8.2 h l.75 / rapi l.312).
    row(
        Feature::DiodeCheck,
        0x0002,
        true,
        true,
        Some(SafetyCheck::Diode),
    ),
    // V: ECF_VENT_REQ_DISABLED 0x0004 (v9 h l.79 / rapi l.360; v8.2 h l.76 / rapi l.334).
    row(
        Feature::VentRequired,
        0x0004,
        true,
        true,
        Some(SafetyCheck::Vent),
    ),
    // G: ECF_GND_CHK_DISABLED 0x0008 (v9 h l.80 / rapi l.333 `ADVPWR`;
    // v8.2 h l.77 / rapi l.322).
    row(
        Feature::GroundCheck,
        0x0008,
        true,
        true,
        Some(SafetyCheck::Ground),
    ),
    // R: ECF_STUCK_RELAY_CHK_DISABLED 0x0010 (v9 h l.81 / rapi l.336 `ADVPWR`;
    // v8.2 h l.78 / rapi l.325).
    row(
        Feature::StuckRelayCheck,
        0x0010,
        true,
        true,
        Some(SafetyCheck::StuckRelay),
    ),
    // F: ECF_GFI_TEST_DISABLED 0x0200 (v9 h l.86 / rapi l.330 `ADVPWR`;
    // v8.2 h l.84 / rapi l.319).
    row(
        Feature::GfiSelfTest,
        0x0200,
        true,
        true,
        Some(SafetyCheck::GfiSelfTest),
    ),
    // T: ECF_TEMP_CHK_DISABLED 0x0400 (v9 h l.87 / rapi l.356 `TEMPERATURE_MONITORING`;
    // v8.2 h l.85 / rapi l.330).
    row(
        Feature::TempCheck,
        0x0400,
        true,
        true,
        Some(SafetyCheck::Temperature),
    ),
    // P: ECF_PP_AUTO_AMPACITY 0x0040, set = enabled (v9 h l.83 / rapi l.351
    // `PP_AUTO_AMPACITY`). On v8.2 the bit is auto-start disabled and there is no `P`.
    row(Feature::PpAutoAmpacity, 0x0040, false, false, None),
    // Z: ECF_RELAY_ZC_DISABLED 0x0800 (v9 h l.92 / rapi l.364 `RELAY_ZC_SWITCH`). Absent
    // on v8.2.
    row(Feature::ZeroCrossingRelay, 0x0800, true, false, None),
    // L: ECF_BOOT_LOCK_DISABLED 0x2000 (v9 h l.89 / rapi l.341 `BOOTLOCK`). Absent on v8.2.
    row(
        Feature::BootLock,
        0x2000,
        true,
        false,
        Some(SafetyCheck::BootLock),
    ),
    // O: ECF_OVERCURRENT_DISABLED 0x4000 (v9 h l.90 / rapi l.346 `OVERCURRENT_THRESHOLD`).
    // Absent on v8.2.
    row(
        Feature::OverCurrentCheck,
        0x4000,
        true,
        false,
        Some(SafetyCheck::OverCurrent),
    ),
];

fn feature_row(feature: Feature) -> Option<&'static FeatureRow> {
    FEATURES.iter().find(|r| r.feature == feature)
}

/// Whether `$FF` for `feature` exists on this generation (it may still be compiled out).
pub fn supports(family: Family, feature: Feature) -> bool {
    feature_row(feature).is_some_and(|r| family == Family::V9 || r.on_v8)
}

/// The feature state shown by `$GE` flags, `None` if the generation has no such feature.
pub fn feature_enabled(family: Family, flags: u16, feature: Feature) -> Option<bool> {
    let r = feature_row(feature).filter(|_| supports(family, feature))?;
    let set = flags & r.bit != 0;
    Some(set != r.inverted)
}

/// Safety checks shown disabled by `$GE` flags, in table order.
pub fn disabled_safety_checks(
    family: Family,
    flags: u16,
) -> impl Iterator<Item = SafetyCheck> + 'static {
    FEATURES.iter().filter_map(move |r| {
        let check = r.safety?;
        (feature_enabled(family, flags, r.feature) == Some(false)).then_some(check)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_codec_feature_has_a_row() {
        for f in [
            Feature::ButtonEnable,
            Feature::BootLock,
            Feature::PpAutoAmpacity,
            Feature::DiodeCheck,
            Feature::GfiSelfTest,
            Feature::GroundCheck,
            Feature::StuckRelayCheck,
            Feature::TempCheck,
            Feature::VentRequired,
            Feature::OverCurrentCheck,
            Feature::ZeroCrossingRelay,
        ] {
            assert!(feature_row(f).is_some(), "{f:?}");
        }
    }

    #[test]
    fn v8_has_no_v9_only_letters() {
        for f in [
            Feature::BootLock,
            Feature::OverCurrentCheck,
            Feature::PpAutoAmpacity,
            Feature::ZeroCrossingRelay,
        ] {
            assert!(!supports(Family::V8, f), "{f:?}");
            assert!(supports(Family::V9, f), "{f:?}");
        }
    }

    #[test]
    fn v9_only_bits_are_not_read_as_safety_checks_on_v8() {
        let all = 0xFFFF;
        let v8: heapless::Vec<SafetyCheck, 8> = disabled_safety_checks(Family::V8, all).collect();
        assert!(!v8.contains(&SafetyCheck::BootLock));
        assert!(!v8.contains(&SafetyCheck::OverCurrent));
        assert_eq!(v8.len(), 6);
        let v9: heapless::Vec<SafetyCheck, 8> = disabled_safety_checks(Family::V9, all).collect();
        assert_eq!(v9.len(), 8);
    }
}
