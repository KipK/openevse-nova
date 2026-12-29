//! Spec `rfid-access`, "A held badge counts once".

use badge_reader::{BadgeNumber, PresentationFilter};
use proptest::prelude::*;

type Polled = Result<Option<BadgeNumber>, ()>;

fn a() -> BadgeNumber {
    BadgeNumber::new(&[1; 4]).unwrap()
}

fn b() -> BadgeNumber {
    BadgeNumber::new(&[2; 4]).unwrap()
}

const EMPTY: Polled = Ok(None);

/// A filter that has seen a clear field, ending at 1500 ms.
fn clear() -> PresentationFilter {
    let mut filter = PresentationFilter::new();
    for at in [0, 500, 1000, 1500] {
        assert_eq!(filter.observe(&EMPTY, at), None);
    }
    filter
}

#[test]
fn scenario_repeated_polls() {
    let mut filter = clear();
    let presented = (1..=10)
        .filter_map(|i| filter.observe(&Ok::<_, ()>(Some(a())), 1500 + i * 500))
        .count();
    assert_eq!(presented, 1);
}

#[test]
fn scenario_missed_reads() {
    let mut filter = clear();
    assert!(filter.observe::<()>(&Ok(Some(a())), 2000).is_some());
    for i in 0..120 {
        let held = i % 3 == 0;
        let poll: Polled = Ok(held.then(a));
        assert_eq!(filter.observe(&poll, 2500 + i * 500), None);
    }
}

#[test]
fn nothing_counts_at_boot_before_a_clear_field() {
    let mut filter = PresentationFilter::new();
    assert_eq!(filter.observe::<()>(&Ok(Some(a())), 0), None);
    for at in [500, 1000, 1500, 2000] {
        filter.observe(&EMPTY, at);
    }
    assert_eq!(filter.observe::<()>(&Ok(Some(a())), 2500), Some(a()));
}

#[test]
fn removal_needs_four_polls_and_1400_ms() {
    for (polls, presented) in [
        (&[2500, 3000, 3500, 3899][..], None),
        (&[2500, 3000, 3500, 3900], Some(a())),
        (&[2500, 3500, 4500], None),
        (&[2500, 9000], None),
        (&[2500, 2501, 2502, 2503, 2504], None),
    ] {
        let mut filter = clear();
        assert!(filter.observe::<()>(&Ok(Some(a())), 2000).is_some());
        for at in polls {
            filter.observe(&EMPTY, *at);
        }
        assert_eq!(filter.observe::<()>(&Ok(Some(a())), 9100), presented);
    }
}

#[test]
fn a_failed_poll_restarts_the_count() {
    let mut filter = clear();
    assert!(filter.observe::<()>(&Ok(Some(a())), 2000).is_some());
    for at in [2500, 3000, 3500] {
        filter.observe(&EMPTY, at);
    }
    filter.observe(&Err(()), 4000);
    for at in [4500, 5000, 5500] {
        filter.observe(&EMPTY, at);
    }
    assert_eq!(filter.observe::<()>(&Ok(Some(a())), 6000), None);
}

#[test]
fn another_number_before_a_clear_field_has_no_effect() {
    let mut filter = clear();
    assert_eq!(filter.observe::<()>(&Ok(Some(a())), 2000), Some(a()));
    assert_eq!(filter.observe::<()>(&Ok(Some(b())), 2500), None);
    assert_eq!(filter.observe::<()>(&Ok(Some(a())), 3000), None);
}

#[test]
fn a_short_failure_keeps_a_clear_field_and_a_failed_reader_does_not() {
    for (back_ms, presented) in [(7000, Some(a())), (11_500, Some(a())), (11_501, None)] {
        let mut filter = clear();
        filter.observe(&Err(()), 2000);
        filter.observe(&Err(()), 6500);
        assert_eq!(filter.observe::<()>(&Ok(Some(a())), back_ms), presented);
    }
}

#[test]
fn a_clear_field_is_needed_again_after_a_failed_reader() {
    let mut filter = clear();
    filter.observe(&Err(()), 2000);
    for at in [20_000, 20_500, 21_000, 21_500] {
        filter.observe(&EMPTY, at);
    }
    assert_eq!(filter.observe::<()>(&Ok(Some(a())), 22_000), Some(a()));
}

proptest! {
    /// A badge never counts twice without at least 4 empty polls spanning 1400 ms between.
    #[test]
    fn never_twice_without_a_removal(
        polls in prop::collection::vec((0u8..4, 0u64..1500), 0..200),
    ) {
        let mut filter = PresentationFilter::new();
        let mut now = 0;
        let mut run: Vec<u64> = Vec::new();
        let mut removed = false;
        for (kind, step) in polls {
            now += step;
            let poll: Polled = match kind {
                0 => Err(()),
                1 => Ok(Some(a())),
                _ => EMPTY,
            };
            let presented = filter.observe(&poll, now);
            if poll == EMPTY {
                run.push(now);
                removed |= run.len() >= 4 && now - run[0] >= 1400;
            } else {
                run.clear();
            }
            if presented.is_some() {
                prop_assert!(removed);
                removed = false;
            }
        }
    }
}
