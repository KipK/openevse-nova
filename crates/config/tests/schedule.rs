//! The schedule and mode Scheduled in the user record (change `m2-schedule-boost`, spec `config`,
//! design D8). L1.
//!
//! Oracles: records are built by the independent builders of `common` (own CRC, own postcard
//! encoding) and by a golden file; what core 1 publishes is a value set by the test, because no
//! command of this image reaches mode Scheduled.
mod common;

use common::rig::{load, unit, Flash, Rig};
use common::*;
use config::{
    decode_user_record, encode, validate_schedule, ConfigManager, DecodeError, Op, OpResult,
    Record, RecordKey, RecordStatus, ScheduleError, Step, UserRecord, LIMIT_WRITE_DELAY_MS,
    NORMAL_WRITE_PERIOD_MS, RETRY_MS,
};
use evse_core::charger::{LimitValue, Mode, SessionLimit, UserSettings};
use evse_core::schedule::Schedule;
use proptest::prelude::*;

const NORMAL: u8 = 0;
const OFF: u8 = 1;
const SCHEDULED: u8 = 3;

fn user(mode: Mode) -> UserSettings {
    UserSettings {
        mode,
        permanent_ma: 16_000,
        temporary: None,
    }
}

fn nights() -> Schedule {
    ScheduleFields::nights().value().expect("fits")
}

fn off_with_slots() -> Schedule {
    Schedule {
        enabled: false,
        ..nights()
    }
}

fn energy_limit() -> SessionLimit {
    SessionLimit {
        value: LimitValue::EnergyWh(10_000),
        from: 6_000,
        reached: false,
    }
}

const LIMIT: LimitFields = (1, 10_000, 6_000, false);

/// Mode Scheduled is never in a record without a schedule that is on (INV9), judged on the bytes.
fn assert_no_pair(bytes: &[u8]) {
    if bytes[2] != SCHEDULED {
        return;
    }
    let s = decode_user_record(bytes).expect("readable").schedule;
    assert!(s.enabled && !s.slots.as_slice().is_empty() && s.zone.is_some());
}

/// The flash writer and what core 1 publishes to it.
struct Unit {
    r: Rig,
    live: UserSettings,
    limit: Option<SessionLimit>,
    /// The user records written, with their time.
    writes: Vec<(u64, Vec<u8>)>,
}

impl Unit {
    /// A commissioned unit that boots on this user record.
    fn booted(record: Vec<u8>, confirmed: bool) -> Unit {
        let mut flash = unit(&installer_bytes(32_000));
        flash.insert(1, record);
        let r = if confirmed {
            Rig::marked(flash)
        } else {
            Rig::boot(flash)
        };
        let (live, limit) = (r.m.boot_settings(), r.m.boot_session_limit());
        let mut u = Unit {
            r,
            live,
            limit,
            writes: Vec::new(),
        };
        u.turn();
        u
    }

    /// In mode Normal, no schedule, the image marked valid.
    fn new() -> Unit {
        Unit::booted(user_bytes(false, 16_000, None), true)
    }

    /// In mode `mode`, stored just now with [`nights`] (Normal is no change: it waits 30 s for the
    /// schedule).
    fn stored_in(mode: Mode) -> Unit {
        let mut u = Unit::new();
        u.put(&nights());
        u.mode(mode);
        if mode == Mode::Normal {
            u.run(LIMIT_WRITE_DELAY_MS);
        }
        let stored = u.stored();
        assert_eq!((stored.settings.mode, stored.schedule), (mode, nights()));
        u.writes.clear();
        u
    }

    fn observe(&mut self) {
        self.r
            .m
            .observe_user(self.r.now, &self.live, self.limit, false);
    }

    /// Core 1 publishes, then every write that is due is made.
    fn turn(&mut self) {
        self.observe();
        for _ in 0..20 {
            let op = match self.r.m.poll_write(self.r.now) {
                None => return,
                Some(Step::Run(op)) => op,
                Some(step) => panic!("{step:?}"),
            };
            if let Op::Write { key, bytes } = &op {
                assert_eq!(*key, RecordKey::User);
                assert_no_pair(bytes);
                self.writes.push((self.r.now, bytes.to_vec()));
            }
            self.r.complete(&op);
        }
        panic!("the writer does not settle");
    }

    fn run(&mut self, ms: u64) {
        assert_eq!(ms % 100, 0);
        for _ in 0..ms / 100 {
            self.r.now += 100;
            self.turn();
        }
    }

    fn mode(&mut self, mode: Mode) {
        self.live.mode = mode;
        self.turn();
    }

    fn put(&mut self, s: &Schedule) {
        self.r.m.set_schedule(self.r.now, s).expect("accepted");
        self.turn();
    }

    fn bytes(&self) -> &[u8] {
        &self.r.flash[&1]
    }

    fn stored(&self) -> UserRecord {
        decode_user_record(self.bytes()).expect("a readable user record")
    }

    /// The boot after a power cut now.
    fn power_cut(&self) -> ConfigManager {
        let m = load(&self.r.flash);
        assert!(!m.warnings().user_settings_lost);
        m
    }

    fn write_times(&self) -> Vec<u64> {
        self.writes.iter().map(|w| w.0).collect()
    }
}

// ---- 2.1 the value and its record ----

#[test]
fn golden_user_record() {
    let bytes = golden("user_80.bin");
    let fields = ScheduleFields {
        sun_outside: true,
        goal_wh: Some(15_000),
        ..ScheduleFields::nights()
    };
    let record = UserRecord {
        settings: UserSettings {
            permanent_ma: 12_000,
            ..user(Mode::Scheduled)
        },
        limit: Some(energy_limit()),
        schedule: fields.value().expect("fits"),
        start_given: false,
    };
    assert_eq!(
        bytes,
        user_schedule_bytes(SCHEDULED, 12_000, Some(LIMIT), &fields)
    );
    assert_eq!(decode_user_record(&bytes), Ok(record));
    assert_eq!(
        encode(&Record::User(record)).expect("valid").to_vec(),
        bytes
    );
}

/// Each part of the schedule is stored without the others, with and without a session limit.
#[test]
fn each_part_of_the_schedule_is_stored_alone() {
    let nothing = ScheduleFields::default();
    let schedules = [
        nothing.clone(),
        ScheduleFields {
            slots: vec![(1, 0, 60)],
            ..nothing.clone()
        },
        ScheduleFields {
            sun_outside: true,
            ..nothing.clone()
        },
        ScheduleFields {
            goal_wh: Some(1_000),
            ..nothing.clone()
        },
        ScheduleFields {
            zone: Some(ZoneFields::paris()),
            ..nothing
        },
        ScheduleFields::nights(),
    ];
    for (limit, stored) in [(None, None), (Some(energy_limit()), Some(LIMIT))] {
        for s in &schedules {
            let record = UserRecord {
                settings: user(Mode::Normal),
                limit,
                schedule: s.value().expect("fits"),
                start_given: false,
            };
            let bytes = encode(&Record::User(record)).expect("valid").to_vec();
            assert_eq!(bytes, user_schedule_bytes(NORMAL, 16_000, stored, s));
            assert_eq!(decode_user_record(&bytes), Ok(record));
        }
    }
}

#[test]
fn scenario_unit_that_never_used_a_schedule() {
    let mut u = Unit::new();
    u.live.permanent_ma = 20_000;
    u.run(31_000);
    u.mode(Mode::Solar);
    u.run(31_000);
    u.limit = Some(energy_limit());
    u.run(31_000);
    let written: Vec<&[u8]> = u.writes.iter().map(|w| w.1.as_slice()).collect();
    assert_eq!(
        written,
        [
            user_mode_bytes(NORMAL, 20_000, None),
            user_mode_bytes(2, 20_000, None),
            user_limit_bytes(2, 20_000, LIMIT),
        ]
    );
}

/// `nights` with one thing changed that the API would refuse, and the field that it names.
fn refused_schedules() -> Vec<(&'static str, ScheduleFields)> {
    let nights = ScheduleFields::nights();
    let slot = |days, start, end| {
        let slots = vec![(127, 0, 60), (days, start, end)];
        let fields = ScheduleFields {
            slots,
            ..ScheduleFields::nights()
        };
        ("slots", fields)
    };
    let zone = |change: &dyn Fn(&mut ZoneFields)| {
        let mut z = ZoneFields::paris();
        change(&mut z);
        let fields = ScheduleFields {
            zone: Some(z),
            ..ScheduleFields::nights()
        };
        ("time_zone", fields)
    };
    let start = |c: Change| zone(&move |z| z.summer = Some((120, c, (10, 5, 7, 180))));
    let end = |c: Change| zone(&move |z| z.summer = Some((120, (3, 5, 7, 120), c)));
    let goal = |wh| {
        let fields = ScheduleFields {
            goal_wh: Some(wh),
            ..ScheduleFields::nights()
        };
        ("goal_wh", fields)
    };
    vec![
        slot(0, 0, 60),
        slot(128, 0, 60),
        slot(1, 1_440, 60),
        slot(1, 0, 1_440),
        slot(1, u16::MAX, u16::MAX),
        (
            "slots",
            ScheduleFields {
                slots: Vec::new(),
                ..nights.clone()
            },
        ),
        (
            "time_zone",
            ScheduleFields {
                zone: None,
                ..nights
            },
        ),
        goal(0),
        goal(999),
        goal(200_001),
        zone(&|z| z.offset_min = -721),
        zone(&|z| z.offset_min = 841),
        zone(&|z| z.summer = Some((841, (3, 5, 7, 120), (10, 5, 7, 180)))),
        zone(&|z| z.summer = Some((-721, (3, 5, 7, 120), (10, 5, 7, 180)))),
        // The offset outside summer time, and one month for both changes.
        zone(&|z| z.summer = Some((60, (3, 5, 7, 120), (10, 5, 7, 180)))),
        zone(&|z| z.summer = Some((120, (3, 1, 7, 120), (3, 5, 7, 180)))),
        start((0, 5, 7, 120)),
        start((13, 5, 7, 120)),
        start((3, 0, 7, 120)),
        start((3, 6, 7, 120)),
        start((3, 5, 0, 120)),
        start((3, 5, 8, 120)),
        start((3, 5, 7, 1_440)),
        end((13, 5, 7, 180)),
        end((10, 6, 7, 180)),
        end((10, 5, 8, 180)),
        end((10, 5, 7, 1_440)),
    ]
}

#[test]
fn scenario_damaged_slot() {
    let zone_named = |name: &str| ScheduleFields {
        zone: Some(ZoneFields {
            name: name.into(),
            ..ZoneFields::paris()
        }),
        ..ScheduleFields::nights()
    };
    // What the domain type cannot even hold.
    let unfit = [
        ScheduleFields {
            slots: vec![(127, 0, 60); 7],
            ..ScheduleFields::nights()
        },
        zone_named(""),
        zone_named(&"z".repeat(41)),
        zone_named("Europe/Orl\u{e9}ans"),
        zone_named("Europe\nParis"),
    ];
    let refused = refused_schedules().into_iter().map(|(_, s)| s);
    for s in refused.chain(unfit) {
        let mut flash = unit(&installer_bytes(32_000));
        flash.insert(1, user_schedule_bytes(NORMAL, 16_000, None, &s));
        let m = load(&flash);
        assert!(
            matches!(m.boot_status(RecordKey::User), RecordStatus::Unreadable(_)),
            "{s:?}"
        );
        assert_eq!(m.boot_settings().mode, Mode::Off);
        assert_eq!(m.boot_settings().permanent_ma, 6_000);
        assert_eq!(m.schedule(), &Schedule::default());
        assert!(m.warnings().user_settings_lost);
    }
    // The bytes themselves are not what is refused.
    let bytes = user_schedule_bytes(NORMAL, 16_000, None, &ScheduleFields::nights());
    assert!(decode_user_record(&bytes).is_ok());
}

#[test]
fn scenario_pair_in_the_stored_record() {
    let nights = ScheduleFields::nights();
    let pairs = [
        ScheduleFields {
            enabled: false,
            slots: Vec::new(),
            ..nights.clone()
        },
        ScheduleFields {
            enabled: false,
            ..nights.clone()
        },
        ScheduleFields {
            slots: Vec::new(),
            ..nights
        },
        ScheduleFields::default(),
    ];
    for s in &pairs {
        let bytes = user_schedule_bytes(SCHEDULED, 16_000, None, s);
        assert!(matches!(
            decode_user_record(&bytes),
            Err(DecodeError::Invalid(_))
        ));
        let mut flash = unit(&installer_bytes(32_000));
        flash.insert(1, bytes);
        let m = load(&flash);
        assert_eq!(m.boot_settings().mode, Mode::Off);
        assert_eq!(m.boot_settings().permanent_ma, 6_000);
        assert!(m.warnings().user_settings_lost);
    }
    // And never encoded.
    for schedule in [Schedule::default(), off_with_slots()] {
        let record = UserRecord {
            settings: user(Mode::Scheduled),
            limit: None,
            schedule,
            start_given: false,
        };
        assert!(encode(&Record::User(record)).is_err());
    }
}

/// A whole valid payload and one byte more, its check correct.
#[test]
fn a_record_with_a_byte_too_many_is_unreadable() {
    let whole = user_schedule_bytes(SCHEDULED, 16_000, Some(LIMIT), &ScheduleFields::nights());
    assert!(decode_user_record(&whole).is_ok());
    for extra in [0, 1, 0xff] {
        let payload = [payload_of(&whole), &[extra]].concat();
        assert_eq!(
            decode_user_record(&stored(1, &payload)),
            Err(DecodeError::Payload)
        );
    }
}

/// `charge-schedule` "On without a slot" and `wall-clock` "An invalid time zone is refused"
/// ("Thirteenth month" among them): refused by name, and nothing changes.
#[test]
fn scenario_on_without_a_slot_or_with_an_invalid_time_zone() {
    let mut u = Unit::stored_in(Mode::Normal);
    for (field, s) in refused_schedules() {
        let value = s.value().expect("fits");
        match u.r.m.set_schedule(u.r.now, &value) {
            Err(ScheduleError::Invalid(e)) => assert_eq!(e.field, field, "{s:?}"),
            other => panic!("{s:?}: {other:?}"),
        }
        assert_eq!(u.r.m.schedule(), &nights());
    }
    u.run(60_000);
    assert_eq!(u.stored().schedule, nights());
    // A schedule that is off may have neither slot nor zone.
    u.put(&Schedule::default());
}

fn change() -> impl Strategy<Value = Change> {
    (0u8..=13, 0u8..=6, 0u8..=8, 0u16..=1_440)
}

/// Mostly valid, each field sometimes just outside its bounds.
fn schedules() -> impl Strategy<Value = ScheduleFields> {
    let slot = (
        prop_oneof![9 => 1u8..=127, 1 => any::<u8>()],
        prop_oneof![9 => 0u16..=1_439, 1 => 1_438u16..=1_441],
        prop_oneof![9 => 0u16..=1_439, 1 => any::<u16>()],
    );
    let offset = || prop_oneof![9 => -720i16..=840, 1 => -725i16..=845, 1 => any::<i16>()];
    let zone = (
        "[ -~]{1,40}",
        offset(),
        proptest::option::of((offset(), change(), change())),
    )
        .prop_map(|(name, offset_min, summer)| ZoneFields {
            name,
            offset_min,
            summer,
        });
    (
        any::<bool>(),
        proptest::collection::vec(slot, 0..=6),
        any::<bool>(),
        proptest::option::of(prop_oneof![9 => 1_000u32..=200_000, 1 => any::<u32>()]),
        proptest::option::of(zone),
    )
        .prop_map(
            |(enabled, slots, sun_outside, goal_wh, zone)| ScheduleFields {
                enabled,
                slots,
                sun_outside,
                goal_wh,
                zone,
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_000))]

    /// `config` and `evse-core` agree on what is valid, and a valid schedule is written as the
    /// independent builder writes it and reads back.
    #[test]
    fn any_schedule_is_refused_or_round_trips(s in schedules(), limit in any::<bool>()) {
        let schedule = s.value().expect("fits");
        prop_assert_eq!(validate_schedule(&schedule).is_ok(), schedule.is_valid());
        let mode = if s.enabled { Mode::Scheduled } else { Mode::Off };
        let record = UserRecord {
            settings: user(mode),
            limit: limit.then(energy_limit),
            schedule, start_given: false,
        };
        let stored = user_schedule_bytes(
            if s.enabled { SCHEDULED } else { OFF },
            16_000,
            limit.then_some(LIMIT),
            &s,
        );
        match encode(&Record::User(record)) {
            Ok(bytes) => {
                prop_assert!(schedule.is_valid());
                prop_assert_eq!(bytes.to_vec(), stored);
                prop_assert_eq!(decode_user_record(&bytes), Ok(record));
            }
            Err(_) => {
                prop_assert!(!schedule.is_valid());
                prop_assert!(decode_user_record(&stored).is_err());
            }
        }
    }

    /// Damage under a valid check: no panic, and whatever reads is valid.
    #[test]
    fn damaged_user_payloads(
        mode in 0u8..=4,
        cut in 0usize..90,
        at in 0usize..90,
        flip in any::<u8>(),
        tail in proptest::collection::vec(any::<u8>(), 0..4),
    ) {
        // Damage of a real payload: random bytes alone seldom pass the first fields.
        let whole = user_schedule_bytes(mode, 16_000, None, &ScheduleFields::nights());
        let mut p = payload_of(&whole).to_vec();
        if let Some(b) = p.get_mut(at) {
            *b ^= flip;
        }
        if cut < p.len() {
            p.truncate(cut);
            p.extend(tail);
        }
        let bytes = stored(1, &p);
        if let Ok(record) = decode_user_record(&bytes) {
            prop_assert!(record.schedule.is_valid());
            assert_no_pair(&bytes);
        }
    }
}

// ---- 2.2 one value from two owners ----

#[test]
fn scenario_schedule_stored() {
    let mut u = Unit::new();
    let schedule = Schedule {
        sun_outside: true,
        goal_wh: Some(15_000),
        random_start_min: 30,
        ..nights()
    };
    u.put(&schedule);
    assert_eq!(u.r.m.schedule(), &schedule, "in force at once");
    assert!(u.writes.is_empty(), "a schedule alone waits");
    u.run(31_000);
    assert_eq!(u.write_times(), [LIMIT_WRITE_DELAY_MS]);
    let m = u.power_cut();
    assert_eq!(m.schedule(), &schedule);
    assert_eq!(m.boot_settings(), user(Mode::Normal));
}

/// The record of [`ScheduleFields::nights`] with a window, as written.
fn with_window(random_start_min: u8) -> UserRecord {
    UserRecord {
        settings: user(Mode::Normal),
        limit: None,
        schedule: Schedule {
            random_start_min,
            ..nights()
        },
        start_given: false,
    }
}

#[test]
fn scenario_schedule_stored_by_an_earlier_image() {
    let earlier = user_schedule_bytes(NORMAL, 16_000, None, &ScheduleFields::nights());
    assert_eq!(decode_user_record(&earlier), Ok(with_window(0)));
}

/// An older image ignores the entry that it does not know: what is before it is the record of a
/// schedule without a window.
#[test]
fn scenario_older_image_after_a_rollback() {
    let written = |w| {
        encode(&Record::User(with_window(w)))
            .expect("valid")
            .to_vec()
    };
    let without = written(0);
    assert_eq!(
        without,
        user_schedule_bytes(NORMAL, 16_000, None, &ScheduleFields::nights())
    );
    let with = written(30);
    assert_eq!(with, with_entries(&without, &entry(2, &[30])));
    assert_eq!(decode_user_record(&with), Ok(with_window(30)));
}

#[test]
fn a_stored_window_out_of_its_range_makes_the_record_unreadable() {
    let known = user_schedule_bytes(NORMAL, 16_000, None, &ScheduleFields::nights());
    let bytes = |w| with_entries(&known, &entry(2, &[w]));
    assert_eq!(decode_user_record(&bytes(60)), Ok(with_window(60)));
    assert!(matches!(
        decode_user_record(&bytes(61)),
        Err(DecodeError::Invalid(e)) if e.field == "random_start_min"
    ));
}

/// The window is left out rather than keep the fixed part, which may carry an Off, from storage.
#[test]
fn a_window_out_of_its_range_never_blocks_the_record() {
    let bytes = encode(&Record::User(with_window(61))).expect("stored without it");
    assert_eq!(decode_user_record(&bytes), Ok(with_window(0)));
    let off = UserRecord {
        settings: user(Mode::Off),
        ..with_window(61)
    };
    let bytes = encode(&Record::User(off)).expect("an Off is stored");
    let read = decode_user_record(&bytes).expect("readable");
    assert_eq!(read.settings.mode, Mode::Off);
    let mut u = Unit::stored_in(Mode::Normal);
    let refused = u.r.m.set_schedule(u.r.now, &with_window(61).schedule);
    assert!(matches!(refused, Err(ScheduleError::Invalid(e)) if e.field == "random_start_min"));
}

#[test]
fn scenario_schedule_saved_every_second() {
    let mut u = Unit::new();
    let mut last = nights();
    for i in 0..600 {
        last.goal_wh = Some(1_000 + i);
        u.put(&last);
        u.run(1_000);
    }
    assert!((19..=21).contains(&u.writes.len()), "{}", u.writes.len());
    u.run(LIMIT_WRITE_DELAY_MS);
    assert_eq!(u.stored().schedule, last);
}

/// A schedule put back to the stored one writes nothing.
#[test]
fn a_schedule_changed_and_changed_back_is_not_written() {
    let mut u = Unit::stored_in(Mode::Normal);
    u.put(&off_with_slots());
    assert!(u.r.m.user_write_pending());
    u.run(10_000);
    u.put(&nights());
    assert!(!u.r.m.user_write_pending());
    u.run(60_000);
    assert!(u.writes.is_empty());
}

#[test]
fn scenario_mode_scheduled_right_after_the_schedule() {
    let mut u = Unit::new();
    u.put(&nights());
    u.run(100);
    u.mode(Mode::Scheduled);
    u.run(1_500);
    assert_eq!(u.writes.len(), 1);
    let m = u.power_cut();
    assert_eq!(m.boot_settings().mode, Mode::Scheduled);
    assert_eq!(m.schedule(), &nights());
}

#[test]
fn scenario_off_right_after_a_schedule() {
    let mut u = Unit::new();
    u.put(&nights());
    u.run(100);
    let at = u.r.now;
    u.mode(Mode::Off);
    // At once, so within the 1000 ms of one write (`nova-nvs`'s wear test bounds its reads).
    assert_eq!(u.write_times(), [at]);
    assert_eq!(u.stored().settings.mode, Mode::Off);
    assert_eq!(u.stored().schedule, nights());
}

#[test]
fn turning_the_schedule_off_is_refused_in_mode_scheduled() {
    let mut u = Unit::stored_in(Mode::Scheduled);
    for off in [off_with_slots(), Schedule::default()] {
        let refused = u.r.m.set_schedule(u.r.now, &off);
        assert_eq!(refused, Err(ScheduleError::ScheduledModeActive));
        assert_eq!(u.r.m.schedule(), &nights());
    }
    // Other slots are accepted.
    u.put(&Schedule {
        goal_wh: Some(5_000),
        ..nights()
    });
    // From the boot on, before core 1 has published anything.
    let mut m = load(&u.r.flash);
    assert_eq!(
        m.set_schedule(0, &off_with_slots()),
        Err(ScheduleError::ScheduledModeActive)
    );
}

/// The schedule turned off by the mode of the turn before, then mode Scheduled: with the writer
/// before, between and after them, and with or without a store under way.
#[test]
fn scenario_both_accepted_at_once() {
    for stored in [Mode::Normal, Mode::Solar, Mode::Off] {
        for off in [off_with_slots(), Schedule::default()] {
            for polled_between in [false, true] {
                for in_flight in [false, true] {
                    let mut u = Unit::stored_in(stored);
                    u.r.now += 60_000;
                    let store = in_flight.then(|| {
                        u.live.permanent_ma = 20_000;
                        u.observe();
                        u.r.now += LIMIT_WRITE_DELAY_MS;
                        u.r.start()
                    });
                    u.r.m
                        .set_schedule(u.r.now, &off)
                        .expect("not Scheduled yet");
                    u.live.mode = Mode::Scheduled;
                    if polled_between {
                        assert!(u.r.m.poll_write(u.r.now).is_none());
                    }
                    u.observe();
                    if let Some(op) = &store {
                        u.r.complete(op);
                    }
                    let at = u.r.now;
                    u.turn();
                    // `turn` has checked every record. Off at once, with the latest schedule.
                    let boot = u.power_cut();
                    assert_eq!(boot.boot_settings().mode, Mode::Off);
                    assert_eq!(u.stored().settings.mode, Mode::Off);
                    if stored != Mode::Off {
                        assert_eq!(u.write_times(), [at]);
                        assert_eq!(u.stored().schedule, off);
                    }
                    u.run(60_000);
                    assert_eq!(u.stored().schedule, off);
                    assert!(!u.r.m.user_write_pending(), "nothing left to write");
                }
            }
        }
    }
}

#[test]
fn scenario_schedule_turned_on_again() {
    let mut u = Unit::stored_in(Mode::Normal);
    u.run(20_000);
    u.r.m
        .set_schedule(u.r.now, &off_with_slots())
        .expect("Normal");
    u.mode(Mode::Scheduled);
    assert_eq!(u.stored().settings.mode, Mode::Off);
    u.run(20_000);
    let on = Schedule {
        goal_wh: Some(5_000),
        ..nights()
    };
    u.put(&on);
    assert_eq!(u.stored().settings.mode, Mode::Scheduled);
    assert_eq!(u.stored().schedule, on);
    u.run(500);
    let at = u.r.now;
    u.mode(Mode::Off);
    assert_eq!(u.writes.last().map(|w| w.0), Some(at));
    assert_eq!(u.stored().settings.mode, Mode::Off);
}

/// A planned restart waits for the Off that replaces a stored mode Scheduled.
#[test]
fn a_restart_waits_for_a_mode_that_buys_less() {
    let mut u = Unit::stored_in(Mode::Normal);
    u.r.m
        .set_schedule(u.r.now, &off_with_slots())
        .expect("Normal");
    assert!(!u.r.m.user_write_due(u.r.now), "not for a schedule");
    u.live.mode = Mode::Scheduled;
    u.observe();
    assert!(u.r.m.user_write_due(u.r.now));
    let mut u = Unit::stored_in(Mode::Scheduled);
    u.live.mode = Mode::Solar;
    u.observe();
    assert!(u.r.m.user_write_due(u.r.now));
}

#[test]
fn scenario_mode_scheduled_restored() {
    let mut u = Unit::stored_in(Mode::Normal);
    u.run(20_000);
    u.mode(Mode::Scheduled);
    u.run(1_500);
    let m = u.power_cut();
    assert_eq!(m.boot_settings().mode, Mode::Scheduled);
    assert_eq!(m.schedule(), &nights());
}

#[test]
fn scenario_solar_right_after_scheduled() {
    let mut u = Unit::stored_in(Mode::Scheduled);
    u.run(2_000);
    let at = u.r.now;
    u.mode(Mode::Solar);
    assert_eq!(u.write_times(), [at]);
    u.run(1_500);
    assert_eq!(u.power_cut().boot_settings().mode, Mode::Solar);
}

#[test]
fn scenario_scheduled_right_after_solar() {
    let mut u = Unit::stored_in(Mode::Solar);
    let stored = u.r.now;
    u.run(2_000);
    u.mode(Mode::Scheduled);
    u.run(1_500);
    assert_eq!(u.power_cut().boot_settings().mode, Mode::Solar);
    u.run(10_000);
    assert_eq!(u.write_times(), [stored + NORMAL_WRITE_PERIOD_MS]);
    assert_eq!(u.stored().settings.mode, Mode::Scheduled);
}

/// Every pair of modes: a stored one that buys more is replaced at once, any other after the
/// period.
#[test]
fn a_mode_that_buys_less_is_stored_at_once() {
    let modes = [Mode::Normal, Mode::Scheduled, Mode::Solar, Mode::Off];
    for (i, from) in modes.into_iter().enumerate() {
        for (j, to) in modes.into_iter().enumerate().filter(|(j, _)| *j != i) {
            // An Off stored over a mode stored just before it.
            let mut u = Unit::stored_in(if from == Mode::Off { Mode::Solar } else { from });
            u.mode(from);
            u.writes.clear();
            u.mode(to);
            // Mode Normal was never changed to: its period is not running.
            let at_once = j > i || from == Mode::Normal;
            assert_eq!(u.writes.len(), usize::from(at_once), "{from:?} to {to:?}");
            u.run(NORMAL_WRITE_PERIOD_MS);
            assert_eq!(u.stored().settings.mode, to);
        }
    }
}

/// At the pace of the scenario, and at one where the period ends in mode Off: the whole round, four
/// writes, then follows each time.
#[test]
fn scenario_flood_of_all_modes() {
    let cycle = [Mode::Normal, Mode::Scheduled, Mode::Solar, Mode::Off];
    for (pace_ms, least) in [(100, 8), (300, 16)] {
        let mut u = Unit::stored_in(Mode::Normal);
        u.r.now += 60_000;
        for i in 0..60_000 / pace_ms {
            u.live.mode = cycle[i as usize % 4];
            u.run(pace_ms);
        }
        u.live.mode = Mode::Off;
        u.run(1_000);
        assert_eq!(u.stored().settings.mode, Mode::Off);
        u.run(60_000);
        assert_eq!(u.stored().settings.mode, Mode::Off);
        let writes = u.writes.len();
        assert!((least..=29).contains(&writes), "{writes} user writes");
    }
}

/// Only the store in flight delays the mode. The figures of a slow store are measured on L2.
#[test]
fn scenario_scheduled_stored_late_when_heap_is_low() {
    const SLOW_MS: u64 = 2_450;
    let mut u = Unit::stored_in(Mode::Solar);
    u.run(NORMAL_WRITE_PERIOD_MS + 100);
    u.live.permanent_ma = 20_000;
    u.observe();
    u.r.now += LIMIT_WRITE_DELAY_MS;
    let slow = u.r.start();
    let changed = u.r.now + 50;
    u.live.mode = Mode::Scheduled;
    u.r.m.observe_user(changed, &u.live, None, false);
    assert!(u.r.m.poll_write(changed).is_none(), "one store at a time");
    u.r.now += SLOW_MS;
    u.r.complete(&slow);
    let op = u.r.start();
    u.r.now += SLOW_MS;
    u.r.complete(&op);
    assert_eq!(u.stored().settings.mode, Mode::Scheduled);
    assert!(u.r.now - changed <= 5_000);
}

/// An unreadable installer record holds the stored currents, not the schedule.
#[test]
fn a_schedule_is_stored_while_the_limits_are_held() {
    let mut flash = unit(&installer_bytes(32_000));
    flash.insert(2, vec![2, 0x80, 0]);
    let mut r = Rig::marked(flash);
    let mut live = r.m.boot_settings();
    live.permanent_ma = 6_000;
    r.m.set_schedule(0, &nights()).expect("valid");
    r.m.observe_user(0, &live, None, false);
    r.now = LIMIT_WRITE_DELAY_MS;
    r.flush();
    assert_eq!(
        r.flash[&1],
        user_schedule_bytes(NORMAL, 16_000, None, &ScheduleFields::nights())
    );
}

#[test]
fn a_commissioning_keeps_the_schedule() {
    // Claimed, not commissioned.
    let mut m = load(&Flash::from([(4, credentials_bytes(1, 2))]));
    m.image_confirmed();
    let live = UserSettings {
        mode: Mode::Scheduled,
        ..m.boot_settings()
    };
    m.set_schedule(0, &nights()).expect("valid");
    m.observe_user(0, &live, None, false);
    m.stage_installer(0, 32_000, 1).expect("valid maximum");
    let Some(Step::Run(Op::Write { key, bytes })) = m.poll_write(0) else {
        panic!("no write");
    };
    assert_eq!(key, RecordKey::User);
    assert_eq!(
        bytes.to_vec(),
        user_schedule_bytes(SCHEDULED, 32_000, None, &ScheduleFields::nights())
    );
}

#[test]
fn the_off_of_a_factory_reset_carries_no_schedule() {
    let mut u = Unit::stored_in(Mode::Scheduled);
    u.r.m.factory_reset(u.r.now);
    assert_eq!(
        u.r.m.set_schedule(u.r.now, &nights()),
        Err(ScheduleError::Resetting)
    );
    let Op::Write { key, bytes } = u.r.start() else {
        panic!("no write");
    };
    assert_eq!(key, RecordKey::User);
    assert_eq!(bytes.to_vec(), user_bytes(true, 16_000, None));
    assert_eq!(u.r.m.schedule(), &Schedule::default());
}

/// The write in flight ends first, in flash or not; the Off without a schedule follows it, and what
/// it wrote does not come back.
#[test]
fn a_factory_reset_during_a_write_with_a_schedule() {
    for written in [true, false] {
        let mut u = Unit::new();
        u.r.m.set_schedule(u.r.now, &nights()).expect("accepted");
        u.live.mode = Mode::Scheduled;
        u.observe();
        let op = u.r.start();
        let Op::Write { bytes, .. } = &op else {
            panic!("no write");
        };
        let nights = ScheduleFields::nights();
        assert_eq!(
            bytes.to_vec(),
            user_schedule_bytes(SCHEDULED, 16_000, None, &nights)
        );
        // The API applies Off, then starts the reset.
        u.live.mode = Mode::Off;
        u.observe();
        u.r.m.factory_reset(u.r.now);
        assert!(u.r.m.poll_write(u.r.now).is_none(), "one at a time");
        if written {
            u.r.complete(&op);
        } else {
            let _ =
                u.r.m
                    .done(u.r.now, RecordKey::User, OpResult::unlatched(false));
        }
        let off = u.r.start();
        let Op::Write { bytes, .. } = &off else {
            panic!("no write");
        };
        assert_eq!(bytes.to_vec(), user_bytes(true, 16_000, None));
        u.r.complete(&off);
        let m = u.power_cut();
        assert_eq!(m.boot_settings().mode, Mode::Off);
        assert_eq!(m.schedule(), &Schedule::default());
        u.r.flush();
        assert!(u.r.m.reset_complete());
        assert!(!u.r.flash.contains_key(&1));
        assert_eq!(u.r.m.schedule(), &Schedule::default());
    }
}

// ---- 2.3 before the image mark ----

/// The schedule is in the format that the previous image reads: it is stored before the mark, and the
/// mark writes nothing more.
#[test]
fn scenario_scheduled_before_the_image_mark() {
    let nights_fields = ScheduleFields::nights();
    for (record, limit) in [
        (user_bytes(false, 16_000, None), None),
        (user_limit_bytes(NORMAL, 16_000, LIMIT), Some(LIMIT)),
    ] {
        let mut u = Unit::booted(record, false);
        u.run(1_000);
        let at = u.r.now;
        u.put(&nights());
        u.run(40_000);
        assert_eq!(u.write_times(), [at + LIMIT_WRITE_DELAY_MS]);
        u.mode(Mode::Scheduled);
        assert_eq!(
            u.bytes(),
            user_schedule_bytes(SCHEDULED, 16_000, limit, &nights_fields)
        );
        assert_eq!(u.writes.len(), 2);
        u.r.m.image_confirmed();
        u.run(60_000);
        assert_eq!(u.writes.len(), 2, "nothing left to write at the mark");
    }
}

/// A change to Off never waits for the mark, and takes the schedule and the session limit with it.
#[test]
fn off_before_the_image_mark_is_stored_at_once() {
    let mut u = Unit::booted(user_limit_bytes(NORMAL, 16_000, LIMIT), false);
    u.put(&nights());
    u.mode(Mode::Off);
    assert_eq!(u.write_times(), [0]);
    assert_eq!(
        u.bytes(),
        user_schedule_bytes(OFF, 16_000, Some(LIMIT), &ScheduleFields::nights())
    );
}

#[test]
fn scenario_cleared_before_the_image_mark() {
    for (limit, cleared) in [
        (None, user_bytes(true, 16_000, None)),
        (Some(LIMIT), user_limit_bytes(OFF, 16_000, LIMIT)),
    ] {
        let read = user_schedule_bytes(OFF, 16_000, limit, &ScheduleFields::nights());
        let mut u = Unit::booted(read, false);
        u.run(1_000);
        let at = u.r.now;
        u.put(&Schedule::default());
        u.run(LIMIT_WRITE_DELAY_MS);
        assert_eq!(u.write_times(), [at + LIMIT_WRITE_DELAY_MS]);
        assert_eq!(u.bytes(), cleared);
        u.r.m.image_confirmed();
        u.run(60_000);
        assert_eq!(u.writes.len(), 1, "nothing left to write at the mark");
        assert!(!u.r.m.user_write_pending());
    }
}

// ---- INV9, INV10 ----

/// The user record at boot.
#[derive(Clone, Copy, Debug)]
enum Read {
    Plain,
    WithLimit,
    WithSchedule,
    Absent,
    Unreadable,
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Mode(Mode),
    Permanent(u32),
    /// One of [`schedule_of`].
    Schedule(u8),
    Limit(bool),
    Confirm,
    Wait(u64),
    Poll,
    Done(bool),
}

/// Off and empty, off with slots, on, on with a goal.
fn schedule_of(n: u8) -> Schedule {
    match n {
        0 => Schedule::default(),
        1 => off_with_slots(),
        2 => nights(),
        _ => Schedule {
            goal_wh: Some(5_000),
            ..nights()
        },
    }
}

fn mode() -> impl Strategy<Value = Mode> {
    prop_oneof![
        2 => Just(Mode::Scheduled),
        1 => Just(Mode::Normal),
        1 => Just(Mode::Solar),
        1 => Just(Mode::Off),
    ]
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        3 => mode().prop_map(Event::Mode),
        1 => (6u32..=32).prop_map(|a| Event::Permanent(a * 1_000)),
        3 => (0u8..4).prop_map(Event::Schedule),
        1 => any::<bool>().prop_map(Event::Limit),
        1 => Just(Event::Confirm),
        3 => prop_oneof![0u64..2_000, 0u64..40_000].prop_map(Event::Wait),
        4 => Just(Event::Poll),
        4 => any::<bool>().prop_map(Event::Done),
    ]
}

/// By what they may buy, the least first.
fn rank(mode: Mode) -> usize {
    [Mode::Off, Mode::Solar, Mode::Scheduled, Mode::Normal]
        .iter()
        .position(|m| *m == mode)
        .expect("four modes")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_000))]

    /// INV9: in any order of modes, schedules, observations and writes, with a power cut at any
    /// step, no record pairs mode Scheduled with a missing schedule. INV10: at the end, whatever is
    /// under way, a mode that buys less than the stored one is the next user write, at once or
    /// [`RETRY_MS`] after a failed one, with the schedule and the limit in force.
    #[test]
    fn inv9_inv10_no_pair_and_a_mode_that_buys_less_never_waits(
        read in prop_oneof![Just(Read::Plain), Just(Read::WithLimit), Just(Read::WithSchedule),
                            Just(Read::Absent), Just(Read::Unreadable)],
        commissioned in any::<bool>(),
        last_ok in any::<bool>(),
        target in mode(),
        events in proptest::collection::vec(event(), 0..50),
    ) {
        let mut flash = unit(&installer_bytes(32_000));
        match read {
            Read::Plain => {}
            Read::WithLimit => {
                flash.insert(1, user_limit_bytes(NORMAL, 16_000, LIMIT));
            }
            Read::WithSchedule => {
                flash.insert(1, user_schedule_bytes(SCHEDULED, 16_000, None, &ScheduleFields::nights()));
            }
            Read::Absent => {
                flash.remove(&1);
            }
            Read::Unreadable => {
                flash.insert(1, vec![1, 0x80, 0]);
            }
        }
        // Without an installer record the stored currents are held (`hold_limits`).
        if !commissioned {
            flash.remove(&2);
        }
        let mut m = load(&flash);
        let mut now = 0;
        let mut live = m.boot_settings();
        let mut limit = m.boot_session_limit();
        let mut in_flight: Option<Vec<u8>> = None;
        let mut failed = false;
        m.observe_user(now, &live, limit, false);
        for e in events {
            match e {
                Event::Mode(mode) => live.mode = mode,
                Event::Permanent(ma) => live.permanent_ma = ma,
                Event::Schedule(n) => {
                    // Judged by the mode last observed, as core 0 does: `live` is observed later.
                    let _ = m.set_schedule(now, &schedule_of(n));
                }
                Event::Limit(on) => limit = on.then(energy_limit),
                Event::Confirm => m.image_confirmed(),
                Event::Wait(ms) => {
                    now += ms;
                    m.observe_user(now, &live, limit, false);
                }
                Event::Poll => {
                    if let Some(step) = m.poll_write(now) {
                        let Step::Run(Op::Write { key, bytes }) = step else {
                            panic!("not a write: {step:?}");
                        };
                        prop_assert_eq!(key, RecordKey::User);
                        assert_no_pair(&bytes);
                        prop_assert!(decode_user_record(&bytes).is_ok());
                        in_flight = Some(bytes.to_vec());
                    }
                }
                Event::Done(ok) => {
                    if let Some(bytes) = in_flight.take() {
                        m.done(now, RecordKey::User, OpResult::unlatched(ok));
                        failed = !ok;
                        if ok {
                            flash.insert(1, bytes);
                        }
                    }
                }
            }
        }

        let schedule = *m.schedule();
        live.mode = target;
        m.observe_user(now, &live, limit, false);
        if let Some(bytes) = in_flight.take() {
            m.done(now, RecordKey::User, OpResult::unlatched(last_ok));
            failed = !last_ok;
            if last_ok {
                flash.insert(1, bytes);
            }
        }
        let expected = match target {
            Mode::Scheduled if !schedule.enabled => Mode::Off,
            mode => mode,
        };
        // A fresh unit is as if mode Normal were stored; a lost record is replaced by Off at once.
        let stored = match flash.get(&1).map(|b| decode_user_record(b)) {
            Some(Ok(r)) => Some(r.settings.mode),
            None if !commissioned => Some(Mode::Normal),
            _ => None,
        };
        let urgent = stored.map_or(expected == Mode::Off, |s| rank(expected) < rank(s));
        if urgent {
            let wait = if failed { RETRY_MS } else { 0 };
            prop_assert!(failed || m.user_write_due(now));
            let step = m.poll_write(now + wait);
            let Some(Step::Run(Op::Write { key, bytes })) = step else {
                panic!("nothing written: {step:?}");
            };
            prop_assert_eq!(key, RecordKey::User);
            assert_no_pair(&bytes);
            let written = decode_user_record(&bytes).expect("readable");
            prop_assert_eq!(written.settings.mode, expected);
            prop_assert_eq!(written.limit, limit);
            prop_assert_eq!(written.schedule, schedule);
        }
    }
}
