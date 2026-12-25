//! Change `m2-schedule-boost`, tasks 1.1 and 1.2: local time (spec `wall-clock`), weekly slots
//! (spec `charge-schedule`) and the next change (spec `local-api`).

use evse_core::schedule::*;
use proptest::prelude::*;

const DAY: u64 = 86_400;
/// UTC midnights of 2027, s. 15 January is a Friday.
const JAN_15: u64 = 1_799_971_200;
const MAR_21: u64 = 1_805_587_200; // Sunday
const MAR_28: u64 = 1_806_192_000; // Sunday, Europe to summer time
const JUL_15: u64 = 1_815_609_600;
const OCT_31: u64 = 1_824_940_800; // Sunday, Europe to winter time

const MON: u8 = 1;
const SUN: u8 = 64;
const WEEKDAYS: u8 = 31;
const EVERY_DAY: u8 = 127;

fn at(day: u64, hour: u64, minute: u64) -> u64 {
    day + hour * 3600 + minute * 60
}

fn change(month: u8, week: u8, weekday: u8, minute: u16) -> Change {
    Change {
        month,
        week,
        weekday,
        minute,
    }
}

fn zone(offset_min: i16, summer: Option<(i16, Change, Change)>) -> Zone {
    Zone {
        name: ZoneName::new("test").unwrap(),
        offset_min,
        summer: summer.map(|(offset_min, start, end)| Summer {
            offset_min,
            start,
            end,
        }),
    }
}

fn paris() -> Zone {
    zone(60, Some((120, change(3, 5, 7, 120), change(10, 5, 7, 180))))
}

fn sydney() -> Zone {
    zone(
        600,
        Some((660, change(10, 1, 7, 120), change(4, 1, 7, 180))),
    )
}

fn slot(days: u8, start: (u16, u16), end: (u16, u16)) -> Slot {
    Slot {
        days,
        start_minute: start.0 * 60 + start.1,
        end_minute: end.0 * 60 + end.1,
    }
}

fn slots(list: &[Slot]) -> Slots {
    Slots::new(list).unwrap()
}

/// (day of week, hour, minute) of the local time at `unix_s`.
fn clock(unix_s: u64, zone: &Zone) -> (u8, u16, u16) {
    let t = local_time(unix_s, zone);
    (t.weekday(), t.day_minute() / 60, t.day_minute() % 60)
}

fn inside(unix_s: u64, zone: &Zone, list: &Slots) -> bool {
    in_slot(local_time(unix_s, zone), list)
}

// Spec wall-clock: "Local time comes from a stored time zone".

#[test]
fn scenario_paris_in_winter_and_summer() {
    assert_eq!(clock(at(JAN_15, 12, 0), &paris()), (5, 13, 0));
    assert_eq!(clock(at(JUL_15, 12, 0), &paris()), (4, 14, 0));
}

#[test]
fn scenario_exact_change() {
    let before = local_time(at(MAR_28, 1, 0) - 1, &paris());
    let after = local_time(at(MAR_28, 1, 0), &paris());
    assert_eq!(before.local_s, (MAR_28 + 2 * 3600 - 1) as i64); // 01:59:59
    assert_eq!(after.local_s, (MAR_28 + 3 * 3600) as i64); // 03:00:00
    assert_eq!((before.offset_min, after.offset_min), (60, 120));
}

#[test]
fn scenario_southern_hemisphere() {
    assert_eq!(local_time(JAN_15, &sydney()).offset_min, 660);
    assert_eq!(local_time(JUL_15, &sydney()).offset_min, 600);
}

#[test]
fn scenario_zone_without_summer_time() {
    let india = zone(330, None);
    for day in 0..400 {
        assert_eq!(local_time(JAN_15 + day * DAY, &india).offset_min, 330);
    }
}

#[test]
fn scenario_zone_changed() {
    let now = at(JAN_15, 12, 0);
    assert_eq!(clock(now, &paris()), (5, 13, 0));
    assert_eq!(clock(now, &zone(-300, None)), (5, 7, 0));
}

// Spec wall-clock: "An invalid time zone is refused" (the refusal itself is `config`'s).

#[test]
fn scenario_thirteenth_month() {
    let mut z = paris();
    assert!(z.is_valid());
    z.summer.as_mut().unwrap().start.month = 13;
    assert!(!z.is_valid());
}

#[test]
fn a_zone_out_of_its_bounds_is_invalid() {
    let start = change(3, 5, 7, 120);
    let end = change(10, 5, 7, 180);
    for bad in [
        zone(-721, None),
        zone(841, None),
        zone(0, Some((841, start, end))),
        zone(60, Some((60, start, end))),
        zone(60, Some((120, start, change(3, 1, 7, 180)))),
        zone(60, Some((120, change(0, 5, 7, 120), end))),
        zone(60, Some((120, change(3, 0, 7, 120), end))),
        zone(60, Some((120, change(3, 6, 7, 120), end))),
        zone(60, Some((120, change(3, 5, 0, 120), end))),
        zone(60, Some((120, change(3, 5, 8, 120), end))),
        zone(60, Some((120, start, change(10, 5, 7, 1440)))),
    ] {
        assert!(!bad.is_valid(), "{bad:?}");
    }
    assert!(zone(-720, None).is_valid());
    assert!(zone(840, None).is_valid());
}

#[test]
fn a_zone_name_is_1_to_40_printable_ascii_bytes() {
    let longest = "a".repeat(40);
    assert_eq!(ZoneName::new(&longest).unwrap().as_str(), longest);
    assert_eq!(
        ZoneName::new("America/Port of Spain").unwrap().as_str(),
        "America/Port of Spain"
    );
    for bad in ["", "Zürich", "a\nb", "a\u{7f}", &"a".repeat(41)] {
        assert_eq!(ZoneName::new(bad), None, "{bad:?}");
    }
}

#[test]
fn values_out_of_bounds_do_not_panic() {
    let wild = zone(
        i16::MIN,
        Some((
            i16::MAX,
            change(0, 0, 0, u16::MAX),
            change(255, 255, 255, u16::MAX),
        )),
    );
    let list = slots(&[Slot {
        days: 255,
        start_minute: u16::MAX,
        end_minute: u16::MAX,
    }]);
    for unix_s in [0, 1, JAN_15, u64::MAX] {
        for z in [wild, zone(i16::MIN, None), zone(i16::MAX, None), paris()] {
            let t = local_time(unix_s, &z);
            let _ = (t.week_minute(), in_slot(t, &list));
            let _ = next_change(unix_s, &z, &list);
        }
    }
}

// Spec charge-schedule: "Slots are weekly and in local time".

#[test]
fn scenario_night_slot() {
    let utc = zone(0, None);
    let night = slots(&[slot(WEEKDAYS, (22, 0), (6, 0))]);
    let saturday = JAN_15 + DAY;
    let monday = JAN_15 + 3 * DAY;
    assert!(inside(at(saturday, 5, 59), &utc, &night));
    assert!(!inside(at(saturday, 6, 0), &utc, &night));
    assert!(!inside(at(monday, 5, 0), &utc, &night));
    assert!(!inside(at(JAN_15, 21, 59), &utc, &night));
    assert!(inside(at(JAN_15, 22, 0), &utc, &night));
}

#[test]
fn scenario_slots_that_touch() {
    let utc = zone(0, None);
    let two = slots(&[
        slot(EVERY_DAY, (22, 0), (0, 0)),
        slot(EVERY_DAY, (0, 0), (2, 0)),
    ]);
    for minute in 0..240 {
        assert!(inside(at(JAN_15, 22, minute), &utc, &two), "{minute}");
    }
    assert_eq!(
        next_change(at(JAN_15, 23, 0), &utc, &two),
        Some(5 * 1440 + 120)
    );
}

#[test]
fn equal_start_and_end_last_24_hours() {
    let utc = zone(0, None);
    let day = slots(&[slot(MON, (8, 0), (8, 0))]);
    let monday = JAN_15 + 3 * DAY;
    assert!(!inside(at(monday, 7, 59), &utc, &day));
    assert!(inside(at(monday, 8, 0), &utc, &day));
    assert!(inside(at(monday + DAY, 7, 59), &utc, &day));
    assert!(!inside(at(monday + DAY, 8, 0), &utc, &day));
}

#[test]
fn scenario_on_without_a_slot() {
    let on = |list: &[Slot], zone| Schedule {
        enabled: true,
        slots: slots(list),
        zone,
        ..Schedule::default()
    };
    let night = slot(EVERY_DAY, (22, 0), (6, 0));
    assert!(on(&[night], Some(paris())).is_valid());
    assert!(!on(&[], Some(paris())).is_valid());
    assert!(!on(&[slot(0, (22, 0), (6, 0))], Some(paris())).is_valid());
    assert!(!on(&[night], None).is_valid());
    assert!(Schedule::default().is_valid());
}

#[test]
fn a_schedule_out_of_its_bounds_is_invalid() {
    let goal = |goal_wh| Schedule {
        goal_wh,
        ..Schedule::default()
    };
    assert!(goal(Some(1_000)).is_valid() && goal(Some(200_000)).is_valid());
    assert!(!goal(Some(999)).is_valid() && !goal(Some(200_001)).is_valid());
    for bad in [
        slot(128, (1, 0), (2, 0)),
        slot(1, (24, 0), (2, 0)),
        slot(1, (1, 0), (24, 0)),
    ] {
        assert!(!bad.is_valid(), "{bad:?}");
    }
    assert_eq!(Slots::new(&[Slot::default(); 7]), None);
}

// Spec charge-schedule: "Clock changes shift no slot".

/// The minutes spent in the slot from `from` for 24 h, and the local time of the last one.
fn minutes_inside(from: u64, list: &Slots) -> (usize, (u8, u16, u16)) {
    let minutes: Vec<u64> = (0..1440)
        .map(|m| from + m * 60)
        .filter(|t| inside(*t, &paris(), list))
        .collect();
    let last = minutes.last().copied().unwrap_or(from);
    (minutes.len(), clock(last, &paris()))
}

#[test]
fn scenario_summer_time_begins() {
    let night = slots(&[slot(EVERY_DAY, (22, 0), (6, 0))]);
    assert_eq!(
        minutes_inside(MAR_28 - DAY / 2, &night),
        (7 * 60, (7, 5, 59))
    );
}

#[test]
fn scenario_summer_time_ends() {
    let night = slots(&[slot(EVERY_DAY, (22, 0), (6, 0))]);
    assert_eq!(
        minutes_inside(OCT_31 - DAY / 2, &night),
        (9 * 60, (7, 5, 59))
    );
}

#[test]
fn scenario_slot_inside_the_missing_hour() {
    let short = slots(&[slot(EVERY_DAY, (2, 10), (2, 50))]);
    assert_eq!(minutes_inside(MAR_28 - DAY / 2, &short).0, 0);
    assert_eq!(minutes_inside(MAR_28 + DAY / 2, &short).0, 40);
}

#[test]
fn a_slot_inside_the_repeated_hour_holds_both_times() {
    let short = slots(&[slot(EVERY_DAY, (2, 10), (2, 50))]);
    assert_eq!(minutes_inside(OCT_31 - DAY / 2, &short).0, 80);
}

// Spec local-api: `now_minute` and `next_minute`.

#[test]
fn scenario_waiting_for_the_night() {
    let night = slots(&[slot(EVERY_DAY, (22, 0), (6, 0))]);
    let tuesday = JAN_15 + 4 * DAY;
    let now = at(tuesday, 18, 0); // 19:00 in Paris
    assert!(!inside(now, &paris(), &night));
    assert_eq!(local_time(now, &paris()).week_minute(), 2580);
    assert_eq!(next_change(now, &paris(), &night), Some(2760));
}

#[test]
fn scenario_next_change_in_the_missing_hour() {
    let short = slots(&[slot(EVERY_DAY, (2, 10), (2, 50))]);
    let now = at(MAR_28, 0, 59);
    assert_eq!(local_time(now, &paris()).week_minute(), 8759);
    assert_eq!(next_change(now, &paris(), &short), Some(10210));
}

#[test]
fn scenario_next_change_in_the_repeated_hour() {
    let short = slots(&[slot(SUN, (2, 10), (2, 50))]);
    let first = at(OCT_31, 0, 55);
    assert_eq!(local_time(first, &paris()).week_minute(), 8815);
    assert_eq!(next_change(first, &paris(), &short), Some(8770));
    let second = first + 3600;
    assert_eq!(local_time(second, &paris()).week_minute(), 8815);
    assert_eq!(next_change(second, &paris(), &short), Some(18850));
}

#[test]
fn scenario_slot_that_loses_a_week() {
    let short = slots(&[slot(SUN, (2, 10), (2, 50))]);
    let now = at(MAR_21, 1, 55);
    assert_eq!(clock(now, &paris()), (7, 2, 55));
    assert_eq!(next_change(now, &paris(), &short), Some(28930));
}

#[test]
fn no_next_change_without_slots_or_when_they_cover_the_week() {
    assert_eq!(next_change(JAN_15, &paris(), &Slots::default()), None);
    let always = slots(&[slot(EVERY_DAY, (8, 0), (8, 0))]);
    assert_eq!(next_change(JAN_15, &paris(), &always), None);
    assert_eq!(next_change(at(MAR_28, 0, 59), &paris(), &always), None);
}

#[test]
fn next_change_with_offsets_more_than_a_day_apart() {
    let far = zone(840, Some((-720, change(6, 1, 1, 60), change(1, 1, 1, 0))));
    assert!(far.is_valid());
    let list = slots(&[
        slot(16, (23, 30), (23, 15)), // Friday
        slot(MON, (0, 0), (2, 0)),
    ]);
    let now = 1_812_277_800;
    let walked = next_change_by_walking(now, &far, &list);
    assert_eq!(
        walked,
        Some(week_minute_at(now, 1_812_280_500, &far)),
        "the walk"
    );
    assert_eq!(next_change(now, &far, &list), walked);
}

/// The last Tuesday of February is the 29th in 2028 and the 23rd in 2027.
#[test]
fn a_change_in_week_5_of_february() {
    let february = zone(0, Some((60, change(2, 5, 2, 120), change(10, 5, 7, 180))));
    let offset = |unix_s| local_time(unix_s, &february).offset_min;
    let feb_29_2028 = 1_835_395_200;
    assert_eq!(offset(at(feb_29_2028, 2, 0) - 1), 0);
    assert_eq!(offset(at(feb_29_2028, 2, 0)), 60);
    let feb_23_2027 = 1_803_340_800;
    assert_eq!(offset(at(feb_23_2027, 2, 0) - 1), 0);
    assert_eq!(offset(at(feb_23_2027, 2, 0)), 60);
}

// The properties.

fn lord_howe() -> Zone {
    zone(
        630,
        Some((660, change(10, 1, 7, 120), change(4, 1, 7, 120))),
    )
}

/// Changes at local midnight, on a Monday: the week boundary of the answer.
fn midnight() -> Zone {
    zone(-180, Some((-120, change(3, 2, 1, 0), change(10, 2, 1, 0))))
}

/// Summer time that starts in the first days of January, at times still December in UTC.
fn january() -> Zone {
    zone(600, Some((660, change(1, 1, 5, 60), change(10, 1, 7, 180))))
}

/// The two offsets as far apart as they may be.
fn far_apart(normal_min: i16, summer_min: i16) -> Zone {
    zone(
        normal_min,
        Some((summer_min, change(6, 1, 1, 60), change(1, 1, 1, 0))),
    )
}

fn any_zone() -> impl Strategy<Value = Zone> {
    prop_oneof![
        4 => Just(paris()),
        2 => Just(sydney()),
        2 => Just(lord_howe()),
        1 => Just(midnight()),
        1 => Just(january()),
        1 => Just(far_apart(840, -720)),
        1 => Just(far_apart(-720, 840)),
        1 => (-720i16..=840).prop_map(|offset| zone(offset, None)),
    ]
}

/// A minute of the day, often around the hours of the changes.
fn any_minute() -> impl Strategy<Value = u16> {
    prop_oneof![
        4 => 0u16..1440,
        3 => 60u16..=240,
        1 => prop_oneof![Just(0u16), Just(60), Just(120), Just(180), Just(1380), Just(1439)],
    ]
}

fn any_slots() -> impl Strategy<Value = Slots> {
    let days = prop_oneof![
        3 => (0u32..7).prop_map(|d| 1u8 << d),
        1 => 1u8..=127,
    ];
    let slot =
        (days, any_minute(), any_minute()).prop_map(|(days, start_minute, end_minute)| Slot {
            days,
            start_minute,
            end_minute,
        });
    proptest::collection::vec(slot, 1..=MAX_SLOTS).prop_map(|list| slots(&list))
}

/// An instant within 16 days of a change of `zone` in 2027, often within hours of it.
fn around_a_change(zone: Zone) -> impl Strategy<Value = u64> {
    let year = JAN_15 - 14 * DAY;
    let mut changes: Vec<u64> = (1..365 * 24)
        .map(|hour| year + hour * 3600)
        .filter(|t| local_time(*t, &zone).offset_min != local_time(t - 3600, &zone).offset_min)
        .collect();
    if changes.is_empty() {
        changes.push(JAN_15);
    }
    let offset = prop_oneof![
        -16 * 86_400i64..16 * 86_400,
        -3 * 86_400i64..3 * 86_400,
        -7_200i64..7_200,
    ];
    (proptest::sample::select(changes), offset).prop_map(|(t, d)| t.saturating_add_signed(d))
}

/// An instant around a change, or around 1 January 2027 or 2028.
fn any_instant(zone: Zone) -> impl Strategy<Value = u64> {
    let new_year = proptest::sample::select(vec![1_798_761_600u64, 1_830_297_600]);
    prop_oneof![
        3 => around_a_change(zone),
        1 => (new_year, -16 * 86_400i64..16 * 86_400)
            .prop_map(|(t, d)| t.saturating_add_signed(d)),
    ]
}

/// The local minute of `unix_s`, from Monday 00:00 of the week of `now`.
fn week_minute_at(now: u64, unix_s: u64, zone: &Zone) -> u32 {
    let start = local_time(now, zone);
    let monday_s = start.local_s.div_euclid(60) * 60 - i64::from(start.week_minute()) * 60;
    let minute = (local_time(unix_s, zone).local_s - monday_s) / 60;
    if minute < 0 {
        (minute + i64::from(WEEK_MINUTES)) as u32
    } else {
        minute as u32
    }
}

/// Walks every UTC minute of 15 days.
fn next_change_by_walking(now: u64, zone: &Zone, list: &Slots) -> Option<u32> {
    let was = inside(now, zone, list);
    (now / 60 + 1..=now / 60 + 15 * 1440)
        .map(|minute| minute * 60)
        .find(|t| inside(*t, zone, list) != was)
        .map(|t| week_minute_at(now, t, zone))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn next_change_agrees_with_a_walk_of_the_minutes(
        (zone, now) in any_zone().prop_flat_map(|z| (Just(z), any_instant(z))),
        list in any_slots(),
    ) {
        prop_assert_eq!(
            next_change(now, &zone, &list),
            next_change_by_walking(now, &zone, &list)
        );
    }

    /// INV6: the answer depends on the local time and the slots alone.
    #[test]
    fn inv6_same_local_time_same_answer(
        (zone, now) in any_zone().prop_flat_map(|z| (Just(z), any_instant(z))),
        list in any_slots(),
        other_offset in -720i16..=840,
        weeks in 1u64..100,
    ) {
        let here = local_time(now, &zone);
        // Another instant, in another zone and week, where the clock shows the same.
        let elsewhere = self::zone(other_offset, None);
        let then = (here.local_s - i64::from(other_offset) * 60) as u64 + weeks * 7 * DAY;
        let there = local_time(then, &elsewhere);
        prop_assert_eq!(there.week_minute(), here.week_minute());
        prop_assert_eq!(in_slot(there, &list), in_slot(here, &list));
    }
}
