//! `unplugged_at_rest` (change `m4-physical-recovery`, design D3, invariant I3), L1.
use rapi::link::{unplugged_at_rest, Health, Observed, Snapshot};

const MAX_AGE_MS: u64 = 2_000;
const NOW_MS: u64 = 100_000;

fn reading(state: u8, vflags: u16, at_ms: u64) -> Snapshot {
    Snapshot {
        state: Some(Observed {
            value: state,
            observed_at_ms: at_ms,
        }),
        vflags: Some(Observed {
            value: vflags,
            observed_at_ms: at_ms,
        }),
        ..Snapshot::default()
    }
}

fn at_rest(snapshot: &Snapshot) -> bool {
    unplugged_at_rest(snapshot, Health::Up, NOW_MS, MAX_AGE_MS)
}

/// Every state with every vflags: state A or asleep, with none of the vehicle (0x0100), the hard fault
/// (0x0002), the relay command (0x0040) and the boot lock (0x4000).
#[test]
fn only_a_rest_state_without_its_four_flags() {
    for state in 0..=u8::MAX {
        for vflags in 0..=u16::MAX {
            let expected = matches!(state, 0x01 | 0xFE) && vflags & 0x4142 == 0;
            assert_eq!(
                at_rest(&reading(state, vflags, NOW_MS)),
                expected,
                "state {state:02x}, vflags {vflags:04x}"
            );
        }
    }
}

#[test]
fn a_missing_or_old_reading_or_a_link_not_up_is_refused() {
    let good = reading(0xFE, 0, NOW_MS - MAX_AGE_MS);
    assert!(at_rest(&good), "the oldest that counts");
    let old = NOW_MS - MAX_AGE_MS - 1;
    let too_old = |mut s: Snapshot, state: bool| {
        if state {
            s.state = reading(0xFE, 0, old).state;
        } else {
            s.vflags = reading(0xFE, 0, old).vflags;
        }
        s
    };
    assert!(!at_rest(&too_old(good.clone(), true)), "old state");
    assert!(!at_rest(&too_old(good.clone(), false)), "old vflags");
    assert!(!at_rest(&reading(0xFE, 0, NOW_MS + 1)), "from the future");
    let mut missing = good.clone();
    missing.vflags = None;
    assert!(!at_rest(&missing), "no vflags");
    let mut missing = good.clone();
    missing.state = None;
    assert!(!at_rest(&missing), "no state");
    for health in [Health::Syncing, Health::Down, Health::Unsupported] {
        assert!(!unplugged_at_rest(&good, health, NOW_MS, MAX_AGE_MS));
    }
    let mut switching_off = good;
    switching_off.switching_off = true;
    assert!(!at_rest(&switching_off), "`$FD` under way");
}
