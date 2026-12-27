//! Local time and the weekly slots of mode Scheduled (change `m2-schedule-boost`, design D2,
//! D3). Pure: the UTC time comes in, nothing is read or kept here.
//!
//! A slot can start after a random delay (change `m3-schedule-random-start`, design D1 to D3): the
//! delay is computed from the instant of the start and the charger's seed, never drawn nor kept.
//! The slots are **in force** in a slot, once that delay has passed.
//!
//! Weekdays are 1 = Monday to 7 = Sunday; in a slot's `days`, Monday is the bit of value 1.
//! Every function is total: a value out of its bounds gives a wrong answer, never a panic.

/// Slots a schedule holds at most.
pub const MAX_SLOTS: usize = 6;
/// Bytes of a zone name at most; the shortest is 1.
pub const MAX_ZONE_NAME_BYTES: usize = 40;
/// Smallest UTC offset of a zone, normal or summer, min.
pub const MIN_OFFSET_MIN: i16 = -720;
/// Largest UTC offset of a zone, normal or summer, min.
pub const MAX_OFFSET_MIN: i16 = 840;
/// Smallest energy goal, Wh.
pub const MIN_GOAL_WH: u32 = 1_000;
/// Largest energy goal, Wh.
pub const MAX_GOAL_WH: u32 = 200_000;
/// Minutes of a day; a minute of day is below it.
pub const DAY_MINUTES: u16 = 1_440;
/// Minutes of a week.
pub const WEEK_MINUTES: u16 = 7 * DAY_MINUTES;
/// Largest random start window, min.
pub const MAX_RANDOM_START_MIN: u8 = 60;

/// The display name of a zone: 1 to 40 printable ASCII bytes. It has no effect on the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneName {
    len: u8,
    /// Zero after `len`, so that the derived equality is the equality of the names.
    bytes: [u8; MAX_ZONE_NAME_BYTES],
}

impl ZoneName {
    /// `None` if empty, too long or not printable ASCII.
    pub fn new(name: &str) -> Option<ZoneName> {
        let len = name.len();
        let printable = name.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
        if !(1..=MAX_ZONE_NAME_BYTES).contains(&len) || !printable {
            return None;
        }
        let mut bytes = [0; MAX_ZONE_NAME_BYTES];
        bytes[..len].copy_from_slice(name.as_bytes());
        Some(ZoneName {
            len: len as u8,
            bytes,
        })
    }

    pub fn as_str(&self) -> &str {
        // Only `new` builds a name, from ASCII.
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

/// When a clock change happens: the Nth or last weekday of a month, at a minute of the local
/// time in force before the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    /// 1 to 12.
    pub month: u8,
    /// 1 to 4, or 5 for the last one of the month.
    pub week: u8,
    /// 1 = Monday to 7 = Sunday.
    pub weekday: u8,
    /// 0 to 1439.
    pub minute: u16,
}

impl Change {
    fn is_valid(&self) -> bool {
        (1..=12).contains(&self.month)
            && (1..=5).contains(&self.week)
            && (1..=7).contains(&self.weekday)
            && self.minute < DAY_MINUTES
    }
}

/// Summer time: its offset (which replaces the normal one) and its two changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summer {
    pub offset_min: i16,
    pub start: Change,
    pub end: Change,
}

/// A time zone as a rule (D3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone {
    pub name: ZoneName,
    /// UTC offset outside summer time.
    pub offset_min: i16,
    pub summer: Option<Summer>,
}

impl Zone {
    /// Every value in its bounds, the two changes in different months and the summer offset
    /// different from the normal one.
    pub fn is_valid(&self) -> bool {
        let offset = MIN_OFFSET_MIN..=MAX_OFFSET_MIN;
        offset.contains(&self.offset_min)
            && self.summer.is_none_or(|s| {
                offset.contains(&s.offset_min)
                    && s.offset_min != self.offset_min
                    && s.start.month != s.end.month
                    && s.start.is_valid()
                    && s.end.is_valid()
            })
    }
}

/// A weekly slot in local minutes. An `end_minute` that is not after `start_minute` is on the
/// next day; equal ones last 24 h.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    /// The days it starts: Monday = 1, Tuesday = 2, ... Sunday = 64.
    pub days: u8,
    /// 0 to 1439.
    pub start_minute: u16,
    /// 0 to 1439.
    pub end_minute: u16,
}

impl Slot {
    /// At least one day, no unknown bit, both minutes below [`DAY_MINUTES`].
    pub fn is_valid(&self) -> bool {
        (1..=0x7f).contains(&self.days)
            && self.start_minute < DAY_MINUTES
            && self.end_minute < DAY_MINUTES
    }
}

/// 0 to [`MAX_SLOTS`] slots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slots {
    len: u8,
    /// Default after `len`.
    items: [Slot; MAX_SLOTS],
}

impl Slots {
    /// `None` for more than [`MAX_SLOTS`]. The slots themselves are not checked.
    pub fn new(slots: &[Slot]) -> Option<Slots> {
        let mut items = [Slot::default(); MAX_SLOTS];
        items.get_mut(..slots.len())?.copy_from_slice(slots);
        Some(Slots {
            len: slots.len() as u8,
            items,
        })
    }

    pub fn as_slice(&self) -> &[Slot] {
        &self.items[..usize::from(self.len)]
    }
}

/// Everything the user sets for mode Scheduled. The default is off and empty.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    pub enabled: bool,
    pub slots: Slots,
    /// The sun may decide outside the slots.
    pub sun_outside: bool,
    /// [`MIN_GOAL_WH`] to [`MAX_GOAL_WH`], counted from plug-in.
    pub goal_wh: Option<u32>,
    pub zone: Option<Zone>,
    /// A slot starts up to this much later, 0 (off) to [`MAX_RANDOM_START_MIN`].
    pub random_start_min: u8,
}

impl Schedule {
    /// Each slot, the goal, the zone and the window valid; while on, at least one slot and a zone.
    pub fn is_valid(&self) -> bool {
        self.slots.as_slice().iter().all(Slot::is_valid)
            && self
                .goal_wh
                .is_none_or(|g| (MIN_GOAL_WH..=MAX_GOAL_WH).contains(&g))
            && self.zone.is_none_or(|z| z.is_valid())
            && self.random_start_min <= MAX_RANDOM_START_MIN
            && (!self.enabled || (!self.slots.as_slice().is_empty() && self.zone.is_some()))
    }
}

/// A local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    /// Seconds since 1970-01-01 00:00 of the local clock.
    pub local_s: i64,
    /// The offset in force.
    pub offset_min: i16,
}

impl LocalTime {
    /// 1 = Monday to 7 = Sunday.
    pub fn weekday(&self) -> u8 {
        // 1970-01-01 was a Thursday.
        (self.local_s.div_euclid(DAY_S) + 3).rem_euclid(7) as u8 + 1
    }

    /// 0 to 1439.
    pub fn day_minute(&self) -> u16 {
        (self.local_s.rem_euclid(DAY_S) / 60) as u16
    }

    /// Minutes since Monday 00:00 of this week (`now_minute` of the state).
    pub fn week_minute(&self) -> u16 {
        u16::from(self.weekday() - 1) * DAY_MINUTES + self.day_minute()
    }
}

const DAY_S: i64 = 86_400;
/// The end of year 9999: a later time is taken as this one, so that no sum overflows.
const MAX_UNIX_S: u64 = 253_402_300_799;
/// How far [`edge`] looks.
const HORIZON_S: i64 = 15 * DAY_S;

/// Days from 1970-01-01 to a date of the proleptic Gregorian calendar (H. Hinnant's method).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    // Years counted from March, so that the leap day is the last one.
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The year of a day counted from 1970-01-01.
fn year_of(days: i64) -> i64 {
    let z = days + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    // January and February belong to the next civil year.
    yoe + z.div_euclid(146_097) * 400 + i64::from(doy >= 306)
}

/// The instant (UTC) of a change of `year`; `before_min` is the offset in force before it.
fn change_utc_s(year: i64, change: Change, before_min: i16) -> i64 {
    let month = i64::from(change.month.clamp(1, 12));
    let first = days_from_civil(year, month, 1);
    let next_first = days_from_civil(year + month / 12, month % 12 + 1, 1);
    // 0 = Monday.
    let weekday = i64::from(change.weekday) + 6;
    let mut day = first
        + (weekday - (first + 3)).rem_euclid(7)
        + 7 * (i64::from(change.week.clamp(1, 5)) - 1);
    if day >= next_first {
        day -= 7; // week 5 is the last one
    }
    day * DAY_S + (i64::from(change.minute) - i64::from(before_min)) * 60
}

/// The offsets of a zone around an instant.
struct Offsets {
    normal_min: i16,
    summer_min: i16,
    /// The changes from two years before to one year after: (instant, offset from then on).
    /// Without summer time, none.
    changes: [Option<(i64, i16)>; 8],
}

impl Offsets {
    fn around(zone: &Zone, unix_s: i64) -> Offsets {
        let mut offsets = Offsets {
            normal_min: zone.offset_min,
            summer_min: zone.offset_min,
            changes: [None; 8],
        };
        if let Some(summer) = zone.summer {
            offsets.summer_min = summer.offset_min;
            let first_year = year_of(unix_s.div_euclid(DAY_S)) - 2;
            for i in 0..4 {
                let year = first_year + i as i64;
                offsets.changes[2 * i] = Some((
                    change_utc_s(year, summer.start, zone.offset_min),
                    summer.offset_min,
                ));
                offsets.changes[2 * i + 1] = Some((
                    change_utc_s(year, summer.end, summer.offset_min),
                    zone.offset_min,
                ));
            }
        }
        offsets
    }

    /// The local time at `unix_s`: the offset is that of the latest change at or before it.
    fn local(&self, unix_s: i64) -> LocalTime {
        let offset_min = self
            .changes
            .iter()
            .flatten()
            .filter(|(at, _)| *at <= unix_s)
            .max_by_key(|(at, _)| *at)
            .map_or(self.normal_min, |(_, offset)| *offset);
        LocalTime {
            local_s: unix_s + i64::from(offset_min) * 60,
            offset_min,
        }
    }
}

/// The local time at `unix_s` (UTC).
pub fn local_time(unix_s: u64, zone: &Zone) -> LocalTime {
    let unix_s = unix_s.min(MAX_UNIX_S) as i64;
    Offsets::around(zone, unix_s).local(unix_s)
}

/// Whether `at` is in any of the slots.
pub fn in_slot(at: LocalTime, slots: &Slots) -> bool {
    let (weekday, minute) = (at.weekday(), at.day_minute());
    let today = 1u8 << (weekday - 1);
    let day_before = 1u8 << ((weekday + 5) % 7);
    slots.as_slice().iter().any(|slot| {
        if slot.end_minute > slot.start_minute {
            slot.days & today != 0 && (slot.start_minute..slot.end_minute).contains(&minute)
        } else {
            (slot.days & today != 0 && minute >= slot.start_minute)
                || (slot.days & day_before != 0 && minute < slot.end_minute)
        }
    })
}

/// The first existing instant after `after_s`, within 15 days of it, at which [`in_slot`]
/// changes. `None` if it does not change.
///
/// The answer can only be an edge of a slot, read with either offset, or a clock change: with
/// 6 slots that is at most 6 slots x 21 days x 2 edges x 2 offsets = 504 candidates and 8
/// changes, each judged in a few dozen operations.
fn edge(offsets: &Offsets, slots: &Slots, after_s: i64) -> Option<i64> {
    let now = offsets.local(after_s);
    let inside = in_slot(now, slots);
    let last_s = after_s.div_euclid(60) * 60 + HORIZON_S;
    let mut next_s: Option<i64> = None;
    let mut consider = |at_s: i64| {
        if at_s > after_s
            && at_s <= next_s.unwrap_or(last_s)
            && in_slot(offsets.local(at_s), slots) != inside
        {
            next_s = Some(at_s);
        }
    };
    for (at_s, _) in offsets.changes.iter().flatten() {
        consider(*at_s);
    }
    let today = now.local_s.div_euclid(DAY_S);
    // The two offsets of a zone may be 26 h apart, so a future instant may carry a local date
    // some days off today's: 3 back (a slot also ends the day after) and 17 ahead.
    for day in today - 3..=today + 17 {
        let bit = 1u8 << ((day + 3).rem_euclid(7));
        for slot in slots.as_slice().iter().filter(|s| s.days & bit != 0) {
            let end_day = day + i64::from(slot.end_minute <= slot.start_minute);
            for edge_s in [
                day * DAY_S + i64::from(slot.start_minute) * 60,
                end_day * DAY_S + i64::from(slot.end_minute) * 60,
            ] {
                consider(edge_s - i64::from(offsets.normal_min) * 60);
                consider(edge_s - i64::from(offsets.summer_min) * 60);
            }
        }
    }

    next_s
}

/// The finaliser of splitmix64: chargers with neighbouring seeds get unrelated delays.
fn mix(seed: u32, start_min: u64) -> u64 {
    let mut z = (u64::from(seed) << 32) ^ start_min;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// When the delay of the start at `start_s`, a whole minute, ends: after at most the window and
/// half the time to the next moment outside every slot.
fn opens(offsets: &Offsets, slots: &Slots, start_s: i64, window_min: u8, seed: u32) -> i64 {
    if window_min == 0 {
        return start_s;
    }
    let window = i64::from(window_min);
    let bound =
        edge(offsets, slots, start_s).map_or(window, |end| window.min((end - start_s) / 120));
    let delay_min = mix(seed, (start_s / 60) as u64) % (bound.max(0) as u64 + 1);
    start_s + delay_min as i64 * 60
}

/// The end of the delay that holds back `now_s`, an instant in a slot; `None` if none does.
fn delayed_until(
    offsets: &Offsets,
    slots: &Slots,
    now_s: i64,
    window_min: u8,
    seed: u32,
) -> Option<i64> {
    if window_min == 0 {
        return None;
    }
    let minute_s = now_s.div_euclid(60) * 60;
    // An earlier start has its delay behind it.
    let start_s = (0..=i64::from(window_min))
        .map(|back| minute_s - back * 60)
        .find(|s| !in_slot(offsets.local(s - 60), slots))?;
    Some(opens(offsets, slots, start_s, window_min, seed)).filter(|end| *end > now_s)
}

/// Whether the slots are in force at `unix_s`: in a slot, and past the random delay of its start.
/// For the tests: production reads this with the next change, from [`in_force_and_next_change`].
pub fn in_force(unix_s: u64, zone: &Zone, slots: &Slots, window_min: u8, seed: u32) -> bool {
    let now_s = unix_s.min(MAX_UNIX_S) as i64;
    let offsets = Offsets::around(zone, now_s);
    in_slot(offsets.local(now_s), slots)
        && delayed_until(&offsets, slots, now_s, window_min, seed).is_none()
}

/// [`in_force`], and the first existing time after `unix_s` at which it changes (`next_minute` of
/// the state): local minutes from Monday 00:00 of the week of `unix_s`, [`WEEK_MINUTES`] or more
/// in a later week. `None` if it does not change.
pub fn in_force_and_next_change(
    unix_s: u64,
    zone: &Zone,
    slots: &Slots,
    window_min: u8,
    seed: u32,
) -> (bool, Option<u32>) {
    let now_s = unix_s.min(MAX_UNIX_S) as i64;
    let offsets = Offsets::around(zone, now_s);
    let now = offsets.local(now_s);
    let inside = in_slot(now, slots);
    let delayed = if inside {
        delayed_until(&offsets, slots, now_s, window_min, seed)
    } else {
        None
    };
    // Outside, the next start and its delay; in force, the end of the slots.
    let next_s = delayed.or_else(|| {
        let edge_s = edge(&offsets, slots, now_s)?;
        Some(if inside {
            edge_s
        } else {
            opens(&offsets, slots, edge_s, window_min, seed)
        })
    });

    let today = now.local_s.div_euclid(DAY_S);
    let monday_s = (today - i64::from(now.weekday() - 1)) * DAY_S;
    let next_minute = next_s.map(|at_s| {
        let minute = (offsets.local(at_s).local_s - monday_s).div_euclid(60);
        // Before this Monday only if the clock goes back over Monday 00:00: the same time of
        // the week is then given.
        if minute < 0 {
            minute.rem_euclid(i64::from(WEEK_MINUTES)) as u32
        } else {
            minute as u32
        }
    });
    (inside && delayed.is_none(), next_minute)
}
