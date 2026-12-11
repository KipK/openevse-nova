//! L1 wear and operation counts of user writes (change `m1-firmware-integration` task 7.2,
//! `m1-config` design D6 "Write semantics and wear"): the records of a commissioned, claimed unit
//! (the same encoder and map as the firmware), then thousands of user-record stores on the 5-sector
//! `nvs` partition of both partition tables, counting the flash calls that reach the flash: sector
//! erases per user write (the backend's garbage collection included) and the write and erase calls
//! of the worst store (each is one `ParkedFlash` operation, design D7).
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use config::{encode, validate_system, Record, RecordKey, SystemInput, BUILD_FLOOR_UNIX_S};
use evse_core::charger::{Mode, TemporarySetting, UserSettings, TEMPORARY_MAX_S};
use nova_nvs::{build_image, Spec, SystemSpec};
use nvs_map::{FlashStats, RamFlash, RecordMap};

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

/// A commissioned, claimed unit: installer, user and credentials records, and the system record
/// of the L2 fixture (`--fixture l2`). `largest`: the system record at its largest (every field
/// at its bound, four extra host names) and an AP password, so every record is present and a
/// garbage collection has the most data to migrate.
fn unit(largest: bool) -> Vec<u8> {
    let spec = Spec {
        system: (!largest).then(|| {
            let mut s = SystemSpec::new("myssid", "mypassword");
            s.hostname = "nova-l2".into();
            s.sntp_server = String::new();
            s
        }),
        ap_psk: largest.then(|| "a".repeat(63)),
        installer_max_ma: Some(32_000),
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
    let system = validate_system(&SystemInput {
        nominal_voltage_mv: 240_000,
        hostname: &"h".repeat(32),
        wifi_ssid: &"s".repeat(32),
        wifi_psk: &"p".repeat(63),
        sntp_server: &long_name('n'),
        extra_host_names: &names,
    })
    .expect("a valid system record");
    let bytes = encode(&Record::System(system)).expect("encodes");
    let mut map = RecordMap::new(RamFlash::new(image), 0..SIZE).expect("five sectors");
    block_on(map.store(RecordKey::System, &bytes)).expect("stored");
    map.flash().bytes().to_vec()
}

/// The `i`-th user write of a toggling client: Off and Normal in turn, a new permanent limit each
/// time, and a temporary limit on every third (the largest user record).
fn user_record(i: u32) -> Vec<u8> {
    let set_at = BUILD_FLOOR_UNIX_S + u64::from(i);
    let user = UserSettings {
        mode: if i.is_multiple_of(2) {
            Mode::Off
        } else {
            Mode::Normal
        },
        permanent_ma: 6_000 + (i * 1_000) % 74_000,
        temporary: i.is_multiple_of(3).then_some(TemporarySetting {
            limit_ma: 80_000,
            set_at_unix_s: set_at,
            until_unix_s: set_at + u64::from(TEMPORARY_MAX_S),
        }),
    };
    encode(&Record::User(user))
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
}

fn user_stores(largest: bool, writes: u32) -> Run {
    let mut map = RecordMap::new(RamFlash::new(unit(largest)), 0..SIZE).expect("five sectors");
    block_on(map.load(|_, _| {})).expect("the unit loads");
    let mut run = Run::default();
    for i in 0..writes {
        let before = map.flash().stats();
        block_on(map.store(RecordKey::User, &user_record(i))).expect("the store succeeds");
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
        Some(user_record(writes - 1)),
        "the last write reads back"
    );
    run
}

/// m1-config D6 wear, measured instead of estimated: 10,000 user writes (Off/Normal toggles with a
/// new limit each time) cost at most 0.008 sector erases each, the garbage collection included,
/// on the L2 fixture's unit and on a unit with every record at its largest. Each store erases at
/// most one sector. The figures are printed for design D6 (`--nocapture`).
#[test]
fn scenario_wear_of_user_writes_is_measured() {
    const WRITES: u32 = 10_000;
    for largest in [false, true] {
        let run = user_stores(largest, WRITES);
        println!(
            "largest={largest}: {WRITES} user writes, {} sector erases ({} collections), {:.4} per write",
            run.erases,
            run.collections,
            f64::from(run.erases) / f64::from(WRITES)
        );
        assert!(run.erases * 1000 <= WRITES * 8, "{} erases", run.erases);
        assert!(run.erases >= WRITES / 200, "no garbage collection measured");
        assert_eq!(run.worst_erases_per_store, 1);
    }
}

/// Design D7 operations of one store: a plain user store is 3 write calls (5 when it opens the
/// next page); one with a garbage
/// collection is at most 18 write and erase calls (the erase plus the migrated items), each one
/// `ParkedFlash` operation with its spacing and core-1 turn. The crate's uncached garbage
/// collection reads the map item by item for every migrated item: tens of thousands of read
/// calls, each a park of its own on the target. Bounds pinned so a change shows (`--nocapture`
/// prints the figures).
#[test]
fn worst_store_operation_counts() {
    for largest in [false, true] {
        let run = user_stores(largest, 3_000);
        println!(
            "largest={largest}: plain store {} write calls, {} reads; worst store {} write/erase calls, {} reads",
            run.worst_plain_ops, run.worst_plain_reads, run.worst_ops, run.worst_reads
        );
        assert!(run.worst_plain_ops <= 5, "{} calls", run.worst_plain_ops);
        assert!(run.worst_ops <= 18, "{} calls", run.worst_ops);
        assert!(run.worst_plain_reads <= 2_000, "{}", run.worst_plain_reads);
        assert!(run.worst_reads <= 50_000, "{}", run.worst_reads);
    }
}
