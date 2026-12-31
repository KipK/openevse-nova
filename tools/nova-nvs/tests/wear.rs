//! L1 wear and operation counts of user writes (change `m1-firmware-integration` task 7.2,
//! `m1-config` design D6 "Write semantics and wear"): the records of a commissioned, claimed unit
//! (the same encoder and map as the firmware), then thousands of user-record stores on the 5-sector
//! `nvs` partition of both partition tables, counting the flash calls that reach the flash: sector
//! erases per user write (the backend's garbage collection included) and the write and erase calls
//! of the worst store (each is one `ParkedFlash` operation, design D7).
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use config::{
    encode, validate_system, validate_vehicle, EnergyRecord, Record, RecordKey, SystemInput,
    UserRecord, VehicleInput, BUILD_FLOOR_UNIX_S,
};
use evse_core::charger::{
    LimitValue, Mode, SessionLimit, TemporarySetting, UserSettings, SESSION_LIMIT_MAX_WH,
    TEMPORARY_MAX_S,
};
use evse_core::schedule::{
    Change, Schedule, Slot, Slots, Summer, Zone, ZoneName, MAX_GOAL_WH, MAX_SLOTS,
    MAX_ZONE_NAME_BYTES, MIN_OFFSET_MIN,
};
use nova_nvs::{build_image, MqttSpec, SheddingSpec, SolarSpec, Spec, SystemSpec};
use nvs_map::{CacheAdmit, FlashStats, RamFlash, RecordMap, CACHE_HOT_LINES, CACHE_LINE};

/// The `nvs` partition of `partitions/min_spiffs.csv` and `openevse_16mb.csv`.
const SIZE: u32 = 0x5000;

fn block_on<F: Future>(f: F) -> F::Output {
    match pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("RamFlash never pends"),
    }
}

/// A 64-byte host name of lowercase labels (`config::is_valid_host_name`), told apart by `c`.
fn long_name(c: char) -> String {
    let label: String = std::iter::repeat_n(c, 31).collect();
    format!("{label}.{label}a")
}

/// The MQTT record at its largest with six topics (554 B): every field at its bound.
fn largest_mqtt() -> MqttSpec {
    let mut m = MqttSpec::new(&long_name('m'), &"c".repeat(23), &"b".repeat(32));
    m.port = 65_535;
    m.protocol = "3.1.1".into();
    m.user = "u".repeat(32);
    m.password = "p".repeat(64);
    m.use_retained = true;
    m.home_assistant = true;
    m.accept_commands = true;
    // Six of them: eight this long do not fit beside these texts.
    for (i, t) in m.topics.iter_mut().enumerate().take(6) {
        *t = format!("m{i}/{}", "x".repeat(49));
    }
    m
}

/// A commissioned, claimed unit: installer, user and credentials records, and the system record
/// of the L2 fixture (`--fixture l2`). `largest`: the system record at its largest (every field
/// at its bound, four extra host names), an AP password, the largest MQTT record and an installer
/// record with shedding and solar settings (29 B), so every record is present and a garbage
/// collection has the most data to migrate.
fn unit(largest: bool) -> Vec<u8> {
    let spec = Spec {
        system: (!largest).then(|| {
            let mut s = SystemSpec::new("myssid", "mypassword");
            s.hostname = "nova-l2".into();
            s.sntp_server = String::new();
            s
        }),
        ap_psk: largest.then(|| "a".repeat(63)),
        mqtt: largest.then(largest_mqtt),
        installer_max_ma: Some(32_000),
        installer_phases: Some(if largest { 3 } else { 1 }),
        shedding: largest.then(|| SheddingSpec {
            power_limit_w: Some(500_000),
            current_limit_ma: Some(1_000_000),
            refresh_delay_s: 600,
            rise_filter_s: 900,
            ..SheddingSpec::default()
        }),
        solar: largest.then(|| SolarSpec {
            accepted_grid_power_w: 5_000,
            hold_s: 3_600,
            ..SolarSpec::default()
        }),
        user_limit_ma: Some(16_000),
        installer_pin: Some("123456".into()),
        pin_salt: Some([7; 16]),
        ..Spec::default()
    };
    let image = build_image(&spec, SIZE).expect("a valid spec");
    if !largest {
        return image;
    }
    let names = [
        long_name('b'),
        long_name('c'),
        long_name('d'),
        long_name('e'),
    ];
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut system = validate_system(&SystemInput {
        nominal_voltage_mv: 240_000,
        hostname: &"h".repeat(32),
        wifi_ssid: &"s".repeat(32),
        wifi_psk: &"p".repeat(63),
        sntp_server: &long_name('n'),
        extra_host_names: &names,
    })
    .expect("a valid system record");
    // Stored, being away from their defaults, and at their longest.
    system.led.brightness_pct = 100;
    system.led.rest_brightness_pct = 100;
    system.led.rest_delay_s = 3_600;
    let bytes = encode(&Record::System(system)).expect("encodes");
    let mut map = RecordMap::new(RamFlash::new(image), 0..SIZE).expect("five sectors");
    block_on(map.store(RecordKey::System, &bytes)).expect("stored");
    map.flash().bytes().to_vec()
}

/// The user writes of a run. `L2Wear` replays `tests/l2/test_flash_churn.py`
/// `test_wear_of_user_writes_through_the_api`: Off at the previous limit, then Normal with a new
/// limit of 6 to 31 A, no temporary limit. The others toggle Off and Normal with a new limit of 6
/// to 79 A each write, and a temporary limit (the largest user record) never, on every third write
/// or on every write. `Limit` and
/// `LimitAndTemporary` (m2-session-limits) put the largest session limit in every
/// record: alone, or with `Always`'s temporary limit. `Schedule` is a typical one (two
/// slots, "Europe/Paris") and nothing else, `LargestSchedule` the largest one beside those two
/// limits, the largest user record (m2-schedule-boost D8). Smaller items fit more per page, so a garbage collection rescans more.
#[derive(Clone, Copy, Debug)]
enum Pattern {
    L2Wear,
    Never,
    EveryThird,
    Always,
    Limit,
    LimitAndTemporary,
    Schedule,
    LargestSchedule,
}

const PATTERNS: [Pattern; 4] = [
    Pattern::L2Wear,
    Pattern::Never,
    Pattern::EveryThird,
    Pattern::Always,
];

fn change(month: u8, minute: u16) -> Change {
    Change {
        month,
        week: 5,
        weekday: 7,
        minute,
    }
}

/// Two slots in Paris.
fn typical_schedule() -> Schedule {
    let slot = |days, start_minute, end_minute| Slot {
        days,
        start_minute,
        end_minute,
    };
    Schedule {
        enabled: true,
        slots: Slots::new(&[slot(127, 1_320, 360), slot(96, 720, 840)]).expect("two"),
        sun_outside: false,
        goal_wh: None,
        random_start_min: 0,
        zone: Some(Zone {
            name: ZoneName::new("Europe/Paris").expect("a name"),
            offset_min: 60,
            summer: Some(Summer {
                offset_min: 120,
                start: change(3, 120),
                end: change(10, 180),
            }),
        }),
    }
}

/// Every part present and every number at its longest.
fn largest_schedule() -> Schedule {
    let slot = Slot {
        days: 127,
        start_minute: 1_438,
        end_minute: 1_439,
    };
    Schedule {
        enabled: true,
        slots: Slots::new(&[slot; MAX_SLOTS]).expect("the most slots"),
        sun_outside: true,
        goal_wh: Some(MAX_GOAL_WH),
        random_start_min: 60,
        zone: Some(Zone {
            name: ZoneName::new(&"z".repeat(MAX_ZONE_NAME_BYTES)).expect("the longest name"),
            offset_min: MIN_OFFSET_MIN,
            summer: Some(Summer {
                offset_min: MIN_OFFSET_MIN + 60,
                start: change(3, 1_439),
                end: change(10, 1_439),
            }),
        }),
    }
}

/// The `i`-th user write of `pattern`.
/// With a stored start (`m5-manual-start` D7), the longest form: 4 B, 3 to 9 % more erases.
fn user_record(i: u32, pattern: Pattern) -> Vec<u8> {
    let set_at = BUILD_FLOOR_UNIX_S + u64::from(i);
    let off = i.is_multiple_of(2);
    let permanent_ma = match pattern {
        // The unit starts at 16 A; write 2k is the Off (limit of write 2k - 1), 2k + 1 the Normal.
        Pattern::L2Wear if i == 0 => 16_000,
        Pattern::L2Wear => 6_000 + ((i - 1) / 2 * 1_000) % 26_000,
        _ => 6_000 + (i * 1_000) % 74_000,
    };
    let temporary = match pattern {
        Pattern::L2Wear | Pattern::Never | Pattern::Limit | Pattern::Schedule => false,
        Pattern::EveryThird => i.is_multiple_of(3),
        Pattern::Always | Pattern::LimitAndTemporary | Pattern::LargestSchedule => true,
    };
    let user = UserSettings {
        mode: if off { Mode::Off } else { Mode::Normal },
        permanent_ma,
        temporary: temporary.then_some(TemporarySetting {
            limit_ma: 80_000,
            set_at_unix_s: set_at,
            until_unix_s: set_at + u64::from(TEMPORARY_MAX_S),
        }),
    };
    let limit = matches!(
        pattern,
        Pattern::Limit | Pattern::LimitAndTemporary | Pattern::LargestSchedule
    )
    .then_some(SessionLimit {
        value: LimitValue::EnergyWh(SESSION_LIMIT_MAX_WH),
        from: u32::MAX - i,
        reached: true,
    });
    let schedule = match pattern {
        Pattern::Schedule => typical_schedule(),
        Pattern::LargestSchedule => largest_schedule(),
        _ => Schedule::default(),
    };
    encode(&Record::User(UserRecord {
        settings: user,
        limit,
        schedule,
        start_given: true,
    }))
    .expect("a valid user record")
    .to_vec()
}

/// Flash calls of a run of user stores.
#[derive(Default)]
struct Run {
    erases: u32,
    /// Stores that erased a sector (garbage collection).
    collections: u32,
    /// Write and erase calls of the worst store, and write calls of the worst store without an
    /// erase.
    worst_ops: u32,
    worst_plain_ops: u32,
    worst_erases_per_store: u32,
    /// Read calls of the worst store, and of the worst store without an erase.
    worst_reads: u32,
    worst_plain_reads: u32,
    /// The longest record, envelope included.
    longest: usize,
}

fn user_stores(largest: bool, pattern: Pattern, writes: u32) -> Run {
    user_stores_with(largest, pattern, writes, nvs_map::always)
}

fn user_stores_with(largest: bool, pattern: Pattern, writes: u32, admit: CacheAdmit) -> Run {
    user_stores_after(0, largest, pattern, writes, admit)
}

/// `writes` stores, counted after `skipped` others: the first ones fill sectors that were never
/// used, and erase nothing.
fn user_stores_after(
    skipped: u32,
    largest: bool,
    pattern: Pattern,
    writes: u32,
    admit: CacheAdmit,
) -> Run {
    user_stores_on(unit(largest), skipped, pattern, writes, admit)
}

/// [`user_stores_after`] on this image.
fn user_stores_on(
    image: Vec<u8>,
    skipped: u32,
    pattern: Pattern,
    writes: u32,
    admit: CacheAdmit,
) -> Run {
    let mut map = RecordMap::new(RamFlash::new(image), 0..SIZE).expect("five sectors");
    map.set_cache_admit(admit);
    block_on(map.load(|_, _| {})).expect("the unit loads");
    let mut run = Run::default();
    for i in 0..skipped + writes {
        let before = map.flash().stats();
        let record = user_record(i, pattern);
        block_on(map.store(RecordKey::User, &record)).expect("the store succeeds");
        if i < skipped {
            continue;
        }
        run.longest = run.longest.max(record.len());
        let after: FlashStats = map.flash().stats();
        let (w, e, r) = (
            after.writes - before.writes,
            after.erases - before.erases,
            after.reads - before.reads,
        );
        run.erases += e;
        run.worst_ops = run.worst_ops.max(w + e);
        run.worst_erases_per_store = run.worst_erases_per_store.max(e);
        run.worst_reads = run.worst_reads.max(r);
        if e == 0 {
            run.worst_plain_ops = run.worst_plain_ops.max(w);
            run.worst_plain_reads = run.worst_plain_reads.max(r);
        } else {
            run.collections += 1;
        }
    }
    let mut user = None;
    block_on(map.load(|k, b| {
        if k == RecordKey::User {
            user = Some(b.to_vec());
        }
    }))
    .expect("the unit loads");
    assert_eq!(
        user,
        Some(user_record(skipped + writes - 1, pattern)),
        "the last write reads back"
    );
    run
}

/// m1-config D6 wear, measured instead of estimated: 10,000 user writes of every [`Pattern`] cost
/// at most 0.0126 sector erases each (0.0086 to 0.0124 measured, the most with a temporary limit on
/// every write), the garbage collection included, on the L2 fixture's unit and on a unit with every
/// record at its largest. It was 0.0062 to 0.0103 before evolve-nvs-config: a record now always holds
/// its schedule and its session limit, even when they are empty. Each store erases at most one sector. The figures
/// are printed for design D6 (`--nocapture`).
#[test]
fn scenario_wear_of_user_writes_is_measured() {
    const WRITES: u32 = 10_000;
    for largest in [false, true] {
        for pattern in PATTERNS {
            let run = user_stores(largest, pattern, WRITES);
            println!(
                "largest={largest} pattern={pattern:?}: {WRITES} user writes, {} sector erases ({} collections), {:.4} per write",
                run.erases,
                run.collections,
                f64::from(run.erases) / f64::from(WRITES)
            );
            assert!(run.erases * 10_000 <= WRITES * 126, "{} erases", run.erases);
            assert!(run.erases >= WRITES / 200, "no garbage collection measured");
            assert_eq!(run.worst_erases_per_store, 1);
        }
    }
}

/// The unit with every record at its largest, and the largest vehicle record beside them
/// (m3-vehicle-data D5): a garbage collection has one more to move. The figures of the other tests are
/// those of a unit without it. Measured: 0.0120 erases per write against 0.0114, 0.0408 against 0.0400
/// with the largest schedule; the worst store 27 calls against 24, 61 reads against 59.
#[test]
fn wear_beside_the_largest_vehicle_record_is_measured() {
    const WRITES: u32 = 10_000;
    let topics = [1, 2, 3, 4].map(|i| format!("v{i}/{}", "x".repeat(49)));
    let vehicle = validate_vehicle(&VehicleInput {
        soc_topic: &topics[0],
        range_topic: &topics[1],
        range_unit: "mi",
        charge_time_left_topic: &topics[2],
        charge_limit_topic: &topics[3],
    })
    .expect("a valid vehicle record");
    let bytes = encode(&Record::Vehicle(vehicle)).expect("encodes");
    let mut map = RecordMap::new(RamFlash::new(unit(true)), 0..SIZE).expect("five sectors");
    block_on(map.store(RecordKey::Vehicle, &bytes)).expect("stored");
    let image = map.flash().bytes().to_vec();
    for pattern in [Pattern::Always, Pattern::LargestSchedule] {
        let run = user_stores_on(image.clone(), 1_000, pattern, WRITES, nvs_map::always);
        println!(
            "vehicle record of {} B, pattern={pattern:?}: {:.4} erases per write; worst store {} write/erase calls, {} reads",
            bytes.len(),
            f64::from(run.erases) / f64::from(WRITES),
            run.worst_ops,
            run.worst_reads,
        );
        assert_eq!(run.worst_erases_per_store, 1);
        assert!(run.worst_ops <= 27, "{} calls", run.worst_ops);
        assert!(run.worst_reads <= 62, "{} reads", run.worst_reads);
    }
}

/// m2-session-limits D6 wear of user records with a session limit: 10,000 writes with the largest session
/// limit cost at most 0.0158 sector erases each with a temporary limit too (0.0146 to 0.0157
/// measured), 0.0125 without (0.0114 to 0.0123), and no store does more than the bounds of `worst_store_operation_counts`
/// and `worst_store_reads_with_the_hot_lines_only`. The figures are printed for design D6
/// (`--nocapture`).
#[test]
fn scenario_wear_of_user_writes_with_a_session_limit_is_measured() {
    const WRITES: u32 = 10_000;
    for largest in [false, true] {
        for (pattern, per_10k) in [(Pattern::Limit, 125), (Pattern::LimitAndTemporary, 158)] {
            let run = user_stores(largest, pattern, WRITES);
            let hot = user_stores_with(largest, pattern, 1_000, lines::<CACHE_HOT_LINES>);
            println!(
                "largest={largest} pattern={pattern:?} ({} B): {} sector erases, {:.4} per write; worst store {} write/erase calls, {} reads, {} with the hot lines only",
                user_record(1, pattern).len(),
                run.erases,
                f64::from(run.erases) / f64::from(WRITES),
                run.worst_ops,
                run.worst_reads,
                hot.worst_reads
            );
            assert!(
                run.erases * 10_000 <= WRITES * per_10k,
                "{} erases",
                run.erases
            );
            assert!(run.erases >= WRITES / 200, "no garbage collection measured");
            assert_eq!(run.worst_erases_per_store, 1);
            assert!(run.worst_plain_ops <= 5, "{} calls", run.worst_plain_ops);
            assert!(run.worst_ops <= 24, "{} calls", run.worst_ops);
            assert!(run.worst_reads <= 60, "{}", run.worst_reads);
            assert!(hot.worst_reads <= 300, "{}", hot.worst_reads);
        }
    }
}

/// m2-schedule-boost D8 wear of user records with a schedule, 10,000 writes of each after 1,000 others,
/// against 100,000 erases of each of the five sectors. The typical record holds the owner's 20 years
/// for an automation that changes a setting every second, a write every 30 s. The floors of the
/// largest record are only what was measured. The figures are printed for design D8 (`--nocapture`).
#[test]
fn scenario_wear_of_user_writes_with_a_schedule_is_measured() {
    const WRITES: u32 = 10_000;
    const SECTOR_CYCLES: f64 = 100_000.0 * 5.0;
    /// `m1-energy-meter`'s 33 B record, `scenario_wear_of_energy_stores_is_measured`.
    const ENERGY_ERASES: f64 = 0.0118;
    for largest in [false, true] {
        // Floors in years: a change every second, then every mode in every 10 s.
        for (pattern, every_second, every_mode) in [
            (Pattern::Schedule, 20.0, 1.9),
            // The entry of `m3-schedule-random-start` took 0.1 year (its D4), the start of
            // `m5-manual-start` 0.4.
            (Pattern::LargestSchedule, 11.4, 0.95),
        ] {
            let run = user_stores_after(1_000, largest, pattern, WRITES, nvs_map::always);
            let hot = user_stores_with(largest, pattern, 1_000, lines::<CACHE_HOT_LINES>);
            let per_write = f64::from(run.erases) / f64::from(WRITES);
            let years = |writes_a_day: f64| SECTOR_CYCLES / (writes_a_day * per_write) / 365.0;
            let normal_use = 8.0 * per_write + 37.0 * ENERGY_ERASES;
            println!(
                "largest={largest} pattern={pattern:?} ({} B): {} sector erases, {per_write:.4} per write; normal use {normal_use:.2} erases a day, {:.0} years; a change every second {:.1} years; every mode in every 10 s {:.1} years; worst store {} write/erase calls, {} reads, {} with the hot lines only",
                run.longest,
                run.erases,
                SECTOR_CYCLES / normal_use / 365.0,
                years(2_880.0),
                years(34_560.0),
                run.worst_ops,
                run.worst_reads,
                hot.worst_reads
            );
            assert!(run.erases >= WRITES / 200, "no garbage collection measured");
            for (writes_a_day, floor) in [(2_880.0, every_second), (34_560.0, every_mode)] {
                let years = years(writes_a_day);
                assert!(years >= floor, "{pattern:?}: {years:.2} years, not {floor}");
            }
            assert_eq!(run.worst_erases_per_store, 1);
            assert!(run.worst_plain_ops <= 5, "{} calls", run.worst_plain_ops);
            assert!(run.worst_ops <= 24, "{} calls", run.worst_ops);
            assert!(run.worst_reads <= 60, "{}", run.worst_reads);
            assert!(hot.worst_reads <= 300, "{}", hot.worst_reads);
        }
    }
}

/// Design D7 operations of one store: a plain user store is 3 write calls (5 when it opens the
/// next page); one with a garbage collection is at most 21 write and erase calls (the erase plus
/// the migrated items of the six keys), each one `ParkedFlash` operation with its spacing and
/// core-1 turn. The crate's uncached garbage collection reads the map item by item for every
/// migrated item (up to 59,165 read calls without the map's read cache, the `L2Wear` pattern);
/// the read cache answers them from 512-byte lines, so the flash sees at most 57 reads of one
/// line each (one core-1 hold each on the target), a plain store 48. Bounds pinned just above the
/// measured figures so a change shows (`--nocapture` prints them). The seventh key (the MQTT
/// record, `m2-mqtt-client` task 2.1) costs a tombstone and more copies in a collecting store:
/// 21 became 24 write/erase calls, 57 became 59 reads (the largest MQTT record
/// included), and a collection's logical reads rose from 10,659 to 11,686. The Off bound on the
/// target is measured by task 6.9.
#[test]
fn worst_store_operation_counts() {
    for largest in [false, true] {
        for pattern in PATTERNS {
            let run = user_stores(largest, pattern, 3_000);
            println!(
                "largest={largest} pattern={pattern:?}: plain store {} write calls, {} reads; worst store {} write/erase calls, {} reads",
                run.worst_plain_ops, run.worst_plain_reads, run.worst_ops, run.worst_reads
            );
            assert!(run.worst_plain_ops <= 5, "{} calls", run.worst_plain_ops);
            assert!(run.worst_ops <= 24, "{} calls", run.worst_ops);
            assert!(run.worst_plain_reads <= 48, "{}", run.worst_plain_reads);
            assert!(run.worst_reads <= 60, "{}", run.worst_reads);
        }
    }
}

/// The worst user store of every pattern with only [`CACHE_HOT_LINES`] cache lines (the
/// firmware's floor under heap pressure, design D14): a few hundred read calls, garbage
/// collections included (`--nocapture` prints them).
#[test]
fn worst_store_reads_with_the_hot_lines_only() {
    for largest in [false, true] {
        for pattern in PATTERNS {
            let run = user_stores_with(largest, pattern, 1_000, lines::<CACHE_HOT_LINES>);
            println!(
                "largest={largest} pattern={pattern:?}: with {CACHE_HOT_LINES} lines worst store {} reads, plain {}",
                run.worst_reads, run.worst_plain_reads
            );
            assert!(run.collections > 0);
            assert!(run.worst_reads <= 300, "{}", run.worst_reads);
        }
    }
}

/// The `i`-th energy store of a charging run: a record of the size of the largest `EnergyV1`
/// (every counter near its maximum, so its varints are the longest), changing at each store.
fn energy_record(i: u32) -> Vec<u8> {
    let step = u64::from(i) + 1;
    encode(&Record::Energy(EnergyRecord {
        total_mwh: u64::MAX - step,
        session_mwh: u64::MAX - 2 * step,
        session_time_s: u32::MAX - i,
        session_open: true,
        importable: false,
        session_started_at_s: u32::MAX,
    }))
    .expect("a valid energy record")
    .to_vec()
}

/// Sector erases and worst-store flash calls of `energy_stores` energy stores, each preceded by
/// `user_per_energy` user stores of `pattern`.
struct EnergyRun {
    stores: u32,
    erases: u32,
    worst_ops: u32,
    worst_erases_per_store: u32,
    energy_len: usize,
}

fn energy_run(pattern: Pattern, user_per_energy: u32, energy_stores: u32) -> EnergyRun {
    let mut map = RecordMap::new(RamFlash::new(unit(false)), 0..SIZE).expect("five sectors");
    block_on(map.load(|_, _| {})).expect("the unit loads");
    let mut run = EnergyRun {
        stores: 0,
        erases: 0,
        worst_ops: 0,
        worst_erases_per_store: 0,
        energy_len: energy_record(0).len(),
    };
    let mut user_i = 0;
    let mut store = |map: &mut RecordMap<RamFlash<Vec<u8>>>, key: RecordKey, bytes: &[u8]| {
        let before = map.flash().stats();
        block_on(map.store(key, bytes)).expect("the store succeeds");
        let after = map.flash().stats();
        let (w, e) = (after.writes - before.writes, after.erases - before.erases);
        run.stores += 1;
        run.erases += e;
        run.worst_ops = run.worst_ops.max(w + e);
        run.worst_erases_per_store = run.worst_erases_per_store.max(e);
    };
    for i in 0..energy_stores {
        for _ in 0..user_per_energy {
            store(&mut map, RecordKey::User, &user_record(user_i, pattern));
            user_i += 1;
        }
        store(&mut map, RecordKey::Energy, &energy_record(i));
    }
    let mut energy = None;
    block_on(map.load(|k, b| {
        if k == RecordKey::Energy {
            energy = Some(b.to_vec());
        }
    }))
    .expect("the unit loads");
    assert_eq!(
        energy,
        Some(energy_record(energy_stores - 1)),
        "the last energy store reads back"
    );
    run
}

/// m2-phases-energy-meter D6: one energy record, the largest one, per 300 s of charging, with the worst
/// user automation of m1-config D6 (one user write per 30 s, a temporary limit on every one: ten
/// user stores per energy store), costs about 0.01 sector erases per store (0.0121 with the worst automation, 0.0138 with
/// the energy record alone), the garbage collection included; each store still erases at most one sector and takes at most 21 write and
/// erase calls. The typical day (3 h of charging, 37 energy stores, a few user writes) and the
/// energy record alone are measured too (`--nocapture` prints the figures for D6).
#[test]
fn scenario_wear_of_energy_stores_is_measured() {
    // 24 h of charging is 289 energy stores: measure 14 such days.
    let worst = energy_run(Pattern::Always, 10, 6_000);
    let typical = energy_run(Pattern::L2Wear, 2, 3_000);
    let alone = energy_run(Pattern::Never, 0, 30_000);
    println!("energy record: {} B encoded", worst.energy_len);
    // Bounds per 10,000 stores, pinned just above the figures measured with the 41 B record: the
    // worst automation 0.0121, the energy record alone 0.0138 (fewer, larger items per page than
    // user records): above the 0.01 of task 2.8 (design D6). Without the date of the session
    // (m4-session-history D2) it was 33 B: 0.0109 and 0.0118.
    for (name, run, bound_per_10k) in [
        ("energy + worst automation", &worst, 123),
        ("energy + 2 user writes per store", &typical, 104),
        ("energy alone", &alone, 140),
    ] {
        println!(
            "{name}: {} stores, {} sector erases, {:.4} per store, worst store {} write/erase calls",
            run.stores,
            run.erases,
            f64::from(run.erases) / f64::from(run.stores),
            run.worst_ops
        );
        assert!(
            run.erases * 10_000 <= run.stores * bound_per_10k,
            "{} erases",
            run.erases
        );
        assert!(run.erases > 0, "no garbage collection measured");
        assert_eq!(run.worst_erases_per_store, 1);
        assert!(run.worst_ops <= 24, "{} calls", run.worst_ops);
    }
    assert!(worst.energy_len >= 41, "the largest record");
}

/// Sector erases and read calls of one installer store of `ma` on a loaded copy of `image`.
fn installer_store(image: &[u8], ma: u32) -> (u32, u32) {
    installer_store_with(image, ma, nvs_map::always)
}

/// [`installer_store`] with the map's read cache admitted by `admit`.
fn installer_store_with(image: &[u8], ma: u32, admit: CacheAdmit) -> (u32, u32) {
    let installer = config::validate_installer(ma, 1).expect("a valid maximum");
    let bytes = encode(&Record::Installer(installer)).expect("encodes");
    let mut map = RecordMap::new(RamFlash::new(image.to_vec()), 0..SIZE).expect("five sectors");
    map.set_cache_admit(admit);
    block_on(map.load(|_, _| {})).expect("the unit loads");
    let before = map.flash().stats();
    block_on(map.store(RecordKey::Installer, &bytes)).expect("the store succeeds");
    let after = map.flash().stats();
    (after.erases - before.erases, after.reads - before.reads)
}

/// `--aged-for-installer-ma` on the L2 chain's unit (`tests/l2/test_reset.py` `chain_unit`: the
/// image of an Off behind a collecting installer store): the unit's records are unchanged, and
/// the next installer store of that maximum collects garbage, where it does not on the fresh
/// image, and so does the next user store. That installer store, an installer record migrating a map full of user items, made the most read
/// calls measured in one store before the map's read cache: 69,228 (831,044 B, the same count as
/// its L2 run `test_off_behind_a_collecting_installer_store`). With the cache the flash sees 49
/// reads of one 512-byte line; pinned just above.
#[test]
fn an_aged_image_makes_the_next_installer_store_collect() {
    let fresh = build_image(&aged_spec(None), SIZE).expect("a valid spec");
    let aged = build_image(&aged_spec(Some(20_000)), SIZE).expect("a valid spec");
    assert_eq!(
        nova_nvs::load_records(&aged),
        nova_nvs::load_records(&fresh)
    );
    assert_eq!(installer_store(&fresh, 20_000).0, 0);
    let (erases, reads) = installer_store(&aged, 20_000);
    println!("collecting installer store: {erases} erase, {reads} reads");
    assert_eq!(erases, 1);
    assert!(reads <= 56, "{reads}");
    // The Off's own store too (`test_off_whose_own_store_collects`).
    let records = nova_nvs::load_records(&aged).expect("loads");
    let (_, user) = records
        .iter()
        .find(|(key, _)| *key == RecordKey::User)
        .expect("a user record");
    let mut map = RecordMap::new(RamFlash::new(aged), 0..SIZE).expect("five sectors");
    block_on(map.load(|_, _| {})).expect("the unit loads");
    let before = map.flash().stats().erases;
    block_on(map.store(RecordKey::User, user)).expect("the store succeeds");
    assert_eq!(map.flash().stats().erases - before, 1);
}

/// `--aged-for-energy`: the energy record is the sixth key of the map, and the next energy store collects
/// garbage (one sector), where it does not on the same image without the ageing.
#[test]
fn an_energy_aged_image_makes_the_next_energy_store_collect() {
    let spec = |aged| Spec {
        aged_for_energy: aged,
        ..aged_spec(None)
    };
    let fresh = build_image(&spec(false), SIZE).expect("a valid spec");
    let aged = build_image(&spec(true), SIZE).expect("a valid spec");
    let energy = encode(&Record::Energy(config::EnergyRecord::ZERO)).expect("encodes");
    let store = |image: &[u8]| {
        let mut map = RecordMap::new(RamFlash::new(image.to_vec()), 0..SIZE).expect("five sectors");
        block_on(map.load(|_, _| {})).expect("the unit loads");
        let before = map.flash().stats();
        block_on(map.store(RecordKey::Energy, &energy)).expect("the store succeeds");
        map.flash().stats().erases - before.erases
    };
    assert_eq!(store(&aged), 1);
    let keys: Vec<_> = nova_nvs::load_records(&aged)
        .expect("loads")
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert!(keys.contains(&RecordKey::Energy), "{keys:?}");
    assert_eq!(
        nova_nvs::load_records(&fresh).expect("loads").len() + 1,
        keys.len(),
        "the energy record is the only addition"
    );
}

/// At most `N` cache lines (the table of slots always admitted).
fn lines<const N: usize>(held: usize, more: usize) -> bool {
    more != CACHE_LINE || held + more <= N * CACHE_LINE
}

/// Design D7/D14 (safety review of task 9.4): the read calls of the collecting installer store
/// of the aged image when the heap admits only so many cache lines, the case of a store made
/// while the UI holds heap. Each new line is a 512 B read and the least recently used line is
/// reused: below the working set of a collection (17 or 18 lines) the lines thrash, with fewer
/// calls than no cache but more bytes; from [`CACHE_HOT_LINES`] (24, admitted by the firmware
/// down to its HTTP heap floor) a few hundred. Bounds pinned just above the measured figures
/// (`--nocapture` prints them).
#[test]
fn reads_of_a_collecting_store_by_cache_line_budget() {
    let aged = build_image(&aged_spec(Some(20_000)), SIZE).expect("a valid spec");
    let budgets: [(usize, CacheAdmit, u32); 11] = [
        (0, lines::<0>, 70_000),
        (1, lines::<1>, 4_000),
        (4, lines::<4>, 3_300),
        (8, lines::<8>, 3_100),
        (16, lines::<16>, 2_100),
        (18, lines::<18>, 320),
        (20, lines::<20>, 300),
        (CACHE_HOT_LINES, lines::<CACHE_HOT_LINES>, 270),
        (32, lines::<32>, 230),
        (39, lines::<39>, 110),
        (40, lines::<40>, 56),
    ];
    for (n, admit, bound) in budgets {
        let (erases, reads) = installer_store_with(&aged, 20_000, admit);
        println!("{n} lines: {reads} reads");
        assert_eq!(erases, 1);
        assert!(reads <= bound, "{n} lines: {reads} reads");
    }
}

/// Read calls (no line of the map's read cache: every logical read) and erases of one installer
/// store of `ma` on a loaded copy of `image`, the crate's stores with or without its key cache.
fn logical_reads(image: &[u8], ma: u32, key_cache: bool) -> (u32, u32) {
    let installer = config::validate_installer(ma, 1).expect("a valid maximum");
    let bytes = encode(&Record::Installer(installer)).expect("encodes");
    let mut map = RecordMap::new(RamFlash::new(image.to_vec()), 0..SIZE).expect("five sectors");
    map.set_cache_admit(lines::<0>);
    map.set_key_cache(key_cache);
    block_on(map.load(|_, _| {})).expect("the unit loads");
    let before = map.flash().stats();
    block_on(map.store(RecordKey::Installer, &bytes)).expect("the store succeeds");
    let after = map.flash().stats();
    (after.reads - before.reads, after.erases - before.erases)
}

/// Design D17 test 8: the logical read calls of the collecting installer store of the aged image
/// (`an_aged_image_makes_the_next_installer_store_collect`), the collection guard's second check
/// included, with the crate's key cache and without it (the crate's lookups rescan the newer
/// pages for every item it copies); and of a plain installer store, which looks nothing up and
/// erases nothing, so the guard does not run: the same with and without. Pinned 10 % above the
/// figures measured (`--nocapture`).
#[test]
fn logical_reads_of_a_store_with_the_key_cache() {
    let aged = build_image(&aged_spec(Some(20_000)), SIZE).expect("a valid spec");
    let fresh = build_image(&aged_spec(None), SIZE).expect("a valid spec");
    let (with, erases) = logical_reads(&aged, 20_000, true);
    let (without, _) = logical_reads(&aged, 20_000, false);
    let (plain, plain_erases) = logical_reads(&fresh, 20_000, true);
    println!("collecting installer store: {with} logical reads with the key cache, {without} without; plain store {plain}");
    assert_eq!((erases, plain_erases), (1, 0));
    assert!(with <= 11_686 * 11 / 10, "{with}");
    assert!(without > 35_000, "{without}");
    assert_eq!(plain, logical_reads(&fresh, 20_000, false).0);
}

fn aged_spec(aged: Option<u32>) -> Spec {
    Spec {
        system: Some({
            let mut s = SystemSpec::new("myssid", "mypassword");
            s.hostname = "nova-l2".into();
            s.sntp_server = String::new();
            s
        }),
        installer_max_ma: Some(16_000),
        installer_phases: Some(1),
        user_limit_ma: Some(16_000),
        installer_pin: Some("123456".into()),
        pin_salt: Some([7; 16]),
        // The seventh key at its largest, so the collection copies it too.
        mqtt: Some(largest_mqtt()),
        aged_for_installer_ma: aged,
        ..Spec::default()
    }
}

/// m2-mqtt-client A32, m2-load-shedding D9: the largest MQTT record of six topics (554 B) takes a
/// map item of 557 B, as any record of 551 B up; the next bytes (M6's TLS fields) cost 4 B more. The item's data
/// is the key byte, the frame (code, zero pad, body, trailer) padded to one byte more than a multiple
/// of the flash word. Measured as the span of flash that a store of the MQTT record leaves
/// programmed, on an empty map (the tombstones of the other kinds, written first, are the same in
/// every run).
#[test]
fn the_mqtt_item_is_557_bytes_for_551_to_554_byte_records() {
    let largest = {
        let spec = Spec {
            mqtt: Some(largest_mqtt()),
            ..Spec::default()
        };
        let image = build_image(&spec, SIZE).expect("a valid spec");
        nova_nvs::load_records(&image)
            .expect("the image loads")
            .into_iter()
            .find(|(k, _)| *k == RecordKey::Mqtt)
            .expect("the MQTT record")
            .1
    };
    assert_eq!(largest.len(), 554, "the largest record of six topics");
    let span = |len: usize| {
        let mut map =
            RecordMap::new(RamFlash::new(vec![0xFF; SIZE as usize]), 0..SIZE).expect("sectors");
        block_on(map.load(|_, _| {})).expect("an empty map loads");
        // Only the length matters to the frame; the body stays a valid-looking record.
        let mut body = largest.clone();
        body.resize(len, 0x5A);
        block_on(map.store(RecordKey::Mqtt, &body)).expect("the store succeeds");
        let bytes = map.flash().bytes();
        bytes
            .iter()
            .rposition(|&b| b != 0xFF)
            .expect("something written")
            + 1
    };
    let (s550, s551, s554, s555) = (span(550), span(551), span(554), span(555));
    println!("span 550: {s550}, 551: {s551}, 554: {s554}, 555: {s555}");
    assert_eq!(s551, s554, "the same item for 551 B and 554 B");
    assert_eq!(s551 - s550, 4, "557 B against 553 B");
    assert_eq!(s555 - s554, 4, "561 B against 557 B");
}
