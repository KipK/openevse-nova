//! Local time and the weekly slots of mode Scheduled (change `m2-schedule-boost`, design D2,
//! D3). Pure: the UTC time comes in, nothing is read or kept here.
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
        todo!()
    }

    pub fn as_str(&self) -> &str {
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
    }

    pub fn as_slice(&self) -> &[Slot] {
        todo!()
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
}

impl Schedule {
    /// Each slot, the goal and the zone valid; while on, at least one slot and a zone.
    pub fn is_valid(&self) -> bool {
        todo!()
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
        todo!()
    }

    /// 0 to 1439.
    pub fn day_minute(&self) -> u16 {
        todo!()
    }

    /// Minutes since Monday 00:00 of this week (`now_minute` of the state).
    pub fn week_minute(&self) -> u16 {
        todo!()
    }
}

/// The local time at `unix_s` (UTC).
pub fn local_time(unix_s: u64, zone: &Zone) -> LocalTime {
    todo!()
}

/// Whether `at` is in any of the slots.
pub fn in_slot(at: LocalTime, slots: &Slots) -> bool {
    todo!()
}

/// The first existing time after `unix_s`, within 15 days, at which [`in_slot`] changes
/// (`next_minute` of the state): local minutes from Monday 00:00 of the week of `unix_s`,
/// [`WEEK_MINUTES`] or more in a later week. `None` if it does not change.
pub fn next_change(unix_s: u64, zone: &Zone, slots: &Slots) -> Option<u32> {
    todo!()
}
