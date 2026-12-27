//! `GET` and `PUT /api/v1/schedule` (change `m2-schedule-boost`, design D9, spec `local-api`
//! "Schedule resource"): user level, the whole document each time. Sans-IO: the router hands the
//! body over unparsed, the glue calls [`put`] with the mode core 1 published, stores what it
//! returns and answers with [`render()`].

use config::{validate_schedule, ScheduleError};
use evse_core::charger::Mode;
use evse_core::schedule::{Change, Schedule, Slot, Slots, Summer, Zone, ZoneName, MAX_SLOTS};
use heapless::Vec;
use serde::Serialize;

use crate::dto::{ClockChangeUpdate, ScheduleUpdate, TimeZoneUpdate};
use crate::error::ApiError;
use crate::render::{self, BufferFull, Reply};
use crate::route::invalid_field;

// A number too wide for its type becomes one that the bounds refuse.
fn narrow8(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(0)
}

fn minute(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

fn offset(value: i32) -> i16 {
    i16::try_from(value).unwrap_or(i16::MAX)
}

fn change(c: ClockChangeUpdate) -> Change {
    Change {
        month: narrow8(c.month),
        week: narrow8(c.week),
        weekday: narrow8(c.weekday),
        minute: minute(c.minute),
    }
}

// A name that no zone can hold is refused here; every other rule is `validate_schedule`'s.
fn zone(z: TimeZoneUpdate) -> Result<Zone, ApiError> {
    let name = ZoneName::new(&z.name).ok_or(ApiError::InvalidField {
        field: "time_zone",
        min: None,
        max: None,
    })?;
    Ok(Zone {
        name,
        offset_min: offset(z.offset_min),
        summer: z.summer.map(|s| Summer {
            offset_min: offset(s.offset_min),
            start: change(s.start),
            end: change(s.end),
        }),
    })
}

/// Shape (400), then the rules (422, naming the field): a valid schedule. The rules are those of
/// storage ([`validate_schedule`]); only what the type cannot hold is refused here.
fn parse(body: &[u8]) -> Result<Schedule, ApiError> {
    let r: ScheduleUpdate = crate::route::parse(body)?;
    let too_many = ApiError::InvalidField {
        field: "slots",
        min: Some(0),
        max: Some(MAX_SLOTS as u32),
    };
    let mut slots: Vec<Slot, MAX_SLOTS> = Vec::new();
    for s in &r.slots {
        slots
            .push(Slot {
                days: narrow8(s.days),
                start_minute: minute(s.start_minute),
                end_minute: minute(s.end_minute),
            })
            .map_err(|_| too_many)?;
    }
    let schedule = Schedule {
        enabled: r.enabled,
        slots: Slots::new(&slots).ok_or(too_many)?,
        sun_outside: r.sun_outside,
        goal_wh: r.goal_wh,
        // Not `narrow8`: its 0 is a valid window.
        random_start_min: u8::try_from(r.random_start_min).unwrap_or(u8::MAX),
        zone: r.time_zone.map(zone).transpose()?,
    };
    validate_schedule(&schedule).map_err(invalid_field)?;
    Ok(schedule)
}

/// What storage refuses, as answered: the glue's `set_schedule` comes after [`put`].
impl From<ScheduleError> for ApiError {
    fn from(e: ScheduleError) -> Self {
        match e {
            ScheduleError::Invalid(field) => invalid_field(field),
            ScheduleError::ScheduledModeActive => Self::ScheduleModeActive,
            ScheduleError::Resetting => Self::Busy,
        }
    }
}

/// `PUT /schedule`: the body of a [`crate::route::Call::PutSchedule`] to the schedule to store,
/// while the mode is `mode`. The refusals come in this order, after those of the router (403,
/// 404, 405, 413, 415): 400, then 422 naming the field, then 409 `schedule_mode_active` for a
/// schedule turned off in mode Scheduled. A mode accepted in the same control turn is not seen
/// here; storage and the charger hold that pair safe (design D8).
///
/// Synchronous and not inlined, so that neither the document nor its parts are part of a task's
/// state: the caller stores the result before its next await.
#[inline(never)]
pub fn put(body: &[u8], mode: Mode) -> Result<Schedule, ApiError> {
    let new = parse(body)?;
    if mode == Mode::Scheduled && !new.enabled {
        return Err(ApiError::ScheduleModeActive);
    }
    Ok(new)
}

#[derive(Serialize)]
struct SlotDoc {
    days: u8,
    start_minute: u16,
    end_minute: u16,
}

#[derive(Serialize)]
struct ChangeDoc {
    month: u8,
    week: u8,
    weekday: u8,
    minute: u16,
}

impl ChangeDoc {
    fn of(c: Change) -> Self {
        ChangeDoc {
            month: c.month,
            week: c.week,
            weekday: c.weekday,
            minute: c.minute,
        }
    }
}

#[derive(Serialize)]
struct SummerDoc {
    offset_min: i16,
    start: ChangeDoc,
    end: ChangeDoc,
}

#[derive(Serialize)]
struct ZoneDoc<'a> {
    name: &'a str,
    offset_min: i16,
    summer: Option<SummerDoc>,
}

#[derive(Serialize)]
struct ScheduleDocument<'a> {
    enabled: bool,
    slots: Vec<SlotDoc, MAX_SLOTS>,
    sun_outside: bool,
    goal_wh: Option<u32>,
    random_start_min: u8,
    time_zone: Option<ZoneDoc<'a>>,
}

/// 200 with the stored schedule, for the `GET` and the `PUT`.
pub fn render(schedule: &Schedule, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let mut slots = Vec::new();
    for s in schedule.slots.as_slice() {
        // Cannot fail: `Slots` holds at most as many.
        let _ = slots.push(SlotDoc {
            days: s.days,
            start_minute: s.start_minute,
            end_minute: s.end_minute,
        });
    }
    let document = ScheduleDocument {
        enabled: schedule.enabled,
        slots,
        sun_outside: schedule.sun_outside,
        goal_wh: schedule.goal_wh,
        random_start_min: schedule.random_start_min,
        time_zone: schedule.zone.as_ref().map(|z| ZoneDoc {
            name: z.name.as_str(),
            offset_min: z.offset_min,
            summer: z.summer.map(|s| SummerDoc {
                offset_min: s.offset_min,
                start: ChangeDoc::of(s.start),
                end: ChangeDoc::of(s.end),
            }),
        }),
    };
    render::json(200, &document, buf)
}
