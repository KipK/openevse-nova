//! Spec "Arbitrary stored bytes" (task 2.4) and "Arbitrary datagram" (task 4.4).
//!
//! Raw bytes rarely get past the CRC, and random payloads rarely get past the first field,
//! so each kind also has its own strategy: arbitrary field values, biased towards the
//! validity boundaries, encoded with the independent builders of `common`. Those tests
//! count successful decodes and assert a minimum, so every validator (temporary limits,
//! PIN records, system strings) is exercised, and compare each decode with an oracle
//! computed from the generated fields. The optional entries are generated the same way, after the
//! fixed part of every kind.
mod common;

use std::cell::Cell;

use common::*;
use config::clock::{parse_reply, Refusal};
use config::{
    decode, decode_credentials, decode_installer, decode_system, decode_user, decode_user_record,
    decode_vehicle, encode, Record, RecordKey, MAX_RECORD_LEN,
};
use evse_core::charger::{LimitValue, Mode, TemporarySetting, UserSettings};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

const KEYS: [RecordKey; 10] = RecordKey::ALL;
const CASES: u32 = 10_000;
const FLOOR_S: u64 = 1_767_225_600;

fn assert_valid_user(u: &UserSettings) {
    assert!((6_000..=80_000).contains(&u.permanent_ma));
    if let Some(t) = u.temporary {
        assert!((6_000..=80_000).contains(&t.limit_ma));
        assert!(t.set_at_unix_s >= FLOOR_S);
        let d = t.until_unix_s - t.set_at_unix_s;
        assert!((60..=86_400).contains(&d));
    }
}

/// Whatever decodes must be inside every D3 range (literal bounds, not the crate's
/// constants), and must re-encode to the same bytes it decodes from again.
fn assert_valid(rec: &Record) {
    match rec {
        Record::User(u) => {
            assert_valid_user(&u.settings);
            match u.limit.map(|l| l.value) {
                Some(LimitValue::DurationS(s)) => assert!((300..=86_400).contains(&s)),
                Some(LimitValue::EnergyWh(wh)) => assert!((1_000..=200_000).contains(&wh)),
                Some(LimitValue::SocPct(pct)) => assert!((1..=100).contains(&pct)),
                Some(LimitValue::RangeKm(n) | LimitValue::RangeMi(n)) => {
                    assert!((10..=1_000).contains(&n));
                }
                None => {}
            }
            // The schedule's own bounds: `schedule.rs`.
            let s = &u.schedule;
            let runs = s.enabled && !s.slots.as_slice().is_empty() && s.zone.is_some();
            assert!(runs || u.settings.mode != Mode::Scheduled);
            assert!(runs || !s.enabled);
        }
        Record::Installer(i) => assert!((6_000..=80_000).contains(&i.max_current_ma())),
        Record::System(s) => {
            assert!((100_000..=260_000).contains(&s.nominal_voltage_mv));
            assert!((1..=32).contains(&s.hostname.len()));
            assert_ne!(s.hostname.as_str(), "localhost");
            assert!(s.wifi_ssid.len() <= 32);
            assert!(s.wifi_ssid.bytes().all(|b| b >= 0x20));
            let psk = s.wifi_psk.expose();
            assert!(psk.is_empty() || (8..=63).contains(&psk.len()));
            assert!(psk.iter().all(|b| (0x20..=0x7e).contains(b)));
            assert!(s.sntp_server.len() <= 64);
            assert!(s.extra_host_names.len() <= 4);
            assert!(s.extra_host_names.iter().all(|n| host_name_oracle(n)));
        }
        Record::Credentials(c) => {
            assert_eq!(c.installer_pin.alg, 1);
            assert!((1_000..=100_000).contains(&c.installer_pin.iterations));
        }
        Record::Provisioning(p) => {
            let psk = p.ap_psk.expose();
            assert!((8..=63).contains(&psk.len()));
            assert!(psk.iter().all(|b| (0x20..=0x7e).contains(b)));
        }
        // Any value is a valid meter; the re-encode below checks it round-trips.
        Record::Energy(_) => {}
        Record::Mqtt(m) => {
            assert!(m.port != 0);
            assert!(!m.enabled || !m.host.is_empty());
            assert!((1..=23).contains(&m.client_id.len()));
            assert!(!m.password.is_set() || !m.user.is_empty());
            assert!((1..=32).contains(&m.base_topic.len()));
            assert_topics(&m.topics());
            assert_http_inputs(m.measurements.http_inputs, &m.topics());
            let signal = &m.measurements.overrun;
            assert!((10..=60).contains(&signal.delay_s));
            assert!(signal.topic.is_empty() || !signal.http);
            let signal = ("grid_overrun_topic", signal.topic.as_str());
            assert_topics(&[&m.topics()[..], &[signal]].concat());
        }
        // Its rules: `rfid.rs`.
        Record::Rfid(r) => assert!(!r.required() || r.badges().next().is_some()),
        Record::Vehicle(v) => {
            assert_topics(&v.topics());
            assert_http_inputs(v.http_inputs, &v.topics());
        }
        // Any digest is a valid verifier.
        Record::InputToken(_) => {}
    }
    let bytes = encode(rec).expect("a decoded record re-encodes");
    assert!(bytes.len() <= MAX_RECORD_LEN);
    let again = decode(rec.key(), &bytes).expect("a re-encoded record decodes");
    assert_eq!(encode(&again).as_deref(), Ok(bytes.as_slice()));
}

fn assert_topics(topics: &[(&str, &str)]) {
    for (n, (_, t)) in topics.iter().enumerate() {
        assert!(t.len() <= 52);
        assert!(!t.contains(['+', '#', '\0']) && !t.starts_with(['$', '/']));
        assert!(t.is_empty() || (!t.ends_with('/') && topics[..n].iter().all(|(_, o)| o != t)));
    }
}

/// Bit n: no topic n, and no bit past the last one.
fn assert_http_inputs(mask: u8, topics: &[(&str, &str)]) {
    for bit in 0..8 {
        if mask & (1 << bit) != 0 {
            assert_eq!(topics.get(bit).map(|(_, t)| *t), Some(""));
        }
    }
}

/// Independent statement of the D3 extra host name rule, over bytes.
fn host_name_oracle(n: &str) -> bool {
    let labels: Vec<&[u8]> = n.as_bytes().split(|&b| b == b'.').collect();
    let label_ok = |l: &&[u8]| {
        (1..=63).contains(&l.len())
            && l.iter()
                .all(|&b| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'-')
            && l[0] != b'-'
            && l[l.len() - 1] != b'-'
    };
    let last = labels[labels.len() - 1];
    let under = |r: &str| n == r || n.ends_with(&format!(".{r}"));
    (1..=64).contains(&n.len())
        && labels.iter().all(label_ok)
        && !last.iter().all(u8::is_ascii_digit)
        && !under("localhost")
        && !under("local")
}

fn check(key: RecordKey, bytes: &[u8]) {
    if let Ok(rec) = decode(key, bytes) {
        assert_eq!(rec.key(), key);
        assert_valid(&rec);
    }
}

/// Run `cases` cases and return how many `f` counted.
fn count_cases<S: Strategy>(strategy: S, f: impl Fn(S::Value) -> bool) -> u32 {
    let hits = Cell::new(0u32);
    let mut runner = TestRunner::new(Config::with_cases(CASES));
    runner
        .run(&strategy, |v| {
            if f(v) {
                hits.set(hits.get() + 1);
            }
            Ok(())
        })
        .unwrap();
    hits.get()
}

/// Mostly near the valid range, sometimes anything.
fn near_u32(lo: u32, hi: u32) -> impl Strategy<Value = u32> {
    prop_oneof![9 => lo.saturating_sub(10)..=hi.saturating_add(10), 1 => any::<u32>()]
}

// ---- user ----

#[derive(Clone, Debug)]
struct UserFields {
    mode: u32,
    permanent_ma: u32,
    option_tag: u8,
    limit_ma: u32,
    set_at_unix_s: u64,
    until_unix_s: u64,
}

fn user_fields() -> impl Strategy<Value = UserFields> {
    (
        prop_oneof![9 => 0u32..=2, 1 => any::<u32>()],
        near_u32(6_000, 80_000),
        prop_oneof![4 => Just(0u8), 5 => Just(1u8), 1 => any::<u8>()],
        near_u32(6_000, 80_000),
        prop_oneof![9 => FLOOR_S - 10..FLOOR_S + 1_000_000_000, 1 => any::<u64>()],
        prop_oneof![9 => 50u64..=86_410, 1 => any::<u64>()],
    )
        .prop_map(
            |(mode, permanent_ma, option_tag, limit_ma, set_at, d)| UserFields {
                mode,
                permanent_ma,
                option_tag,
                limit_ma,
                set_at_unix_s: set_at,
                until_unix_s: set_at.wrapping_add(d),
            },
        )
}

/// Up to the temporary limit: `user_record_payload` adds the rest.
fn user_payload(f: &UserFields) -> Vec<u8> {
    let mut p = varint(u64::from(f.mode));
    p.extend(varint(u64::from(f.permanent_ma)));
    p.push(f.option_tag);
    if f.option_tag == 1 {
        p.extend(varint(u64::from(f.limit_ma)));
        p.extend(varint(f.set_at_unix_s));
        p.extend(varint(f.until_unix_s));
    }
    p
}

/// With no session limit and an empty schedule.
fn user_record_payload(f: &UserFields) -> Vec<u8> {
    let mut p = user_payload(f);
    p.push(0);
    p.extend(schedule_payload(&ScheduleFields::default()));
    p
}

/// Independent oracle: the settings the fields stand for, if valid (design D3).
fn user_oracle(f: &UserFields) -> Option<UserSettings> {
    let mode = match f.mode {
        0 => Mode::Normal,
        1 => Mode::Off,
        2 => Mode::Solar,
        // Scheduled (3) needs a schedule that is on.
        _ => return None,
    };
    let limit_ok = |ma: u32| (6_000..=80_000).contains(&ma);
    if !limit_ok(f.permanent_ma) {
        return None;
    }
    let temporary = match f.option_tag {
        0 => None,
        1 => {
            let d = f.until_unix_s.checked_sub(f.set_at_unix_s)?;
            let ok =
                limit_ok(f.limit_ma) && f.set_at_unix_s >= FLOOR_S && (60..=86_400).contains(&d);
            if !ok {
                return None;
            }
            Some(TemporarySetting {
                limit_ma: f.limit_ma,
                set_at_unix_s: f.set_at_unix_s,
                until_unix_s: f.until_unix_s,
            })
        }
        _ => return None,
    };
    Some(UserSettings {
        mode,
        permanent_ma: f.permanent_ma,
        temporary,
    })
}

#[test]
fn user_records_with_arbitrary_fields() {
    let with_temporary = Cell::new(0u32);
    let decoded = count_cases(user_fields(), |f| {
        let bytes = stored(1, &user_record_payload(&f));
        let got = decode_user(&bytes).ok();
        assert_eq!(got, user_oracle(&f), "{f:?}");
        check(RecordKey::User, &bytes);
        if got.is_some_and(|u| u.temporary.is_some()) {
            with_temporary.set(with_temporary.get() + 1);
        }
        got.is_some()
    });
    assert!(decoded >= 3_000, "only {decoded} user records decoded");
    let t = with_temporary.get();
    assert!(t >= 1_500, "only {t} user records with a temporary limit");
    assert!(decoded < CASES, "the invalid side is exercised too");
}

// ---- installer ----

#[test]
fn installer_records_with_arbitrary_fields() {
    let decoded = count_cases(near_u32(6_000, 80_000), |ma| {
        let bytes = installer_bytes(ma);
        let got = decode_installer(&bytes).ok().map(|i| i.max_current_ma());
        let expect = (6_000..=80_000).contains(&ma).then_some(ma);
        assert_eq!(got, expect, "{ma}");
        check(RecordKey::Installer, &bytes);
        got.is_some()
    });
    assert!(decoded >= 5_000, "only {decoded} installer records decoded");
    assert!(decoded < CASES);
}

// ---- credentials ----

#[test]
fn credentials_records_with_arbitrary_fields() {
    let fields = (
        prop_oneof![9 => Just(1u8), 1 => any::<u8>()],
        near_u32(1_000, 100_000),
        any::<[u8; 16]>(),
        any::<[u8; 32]>(),
    );
    let decoded = count_cases(fields, |(alg, iterations, salt, hash)| {
        // postcard: `u8` as one raw byte, `u32` as a varint, byte arrays as raw bytes.
        let mut p = vec![alg];
        p.extend(varint(u64::from(iterations)));
        p.extend(salt);
        p.extend(hash);
        let bytes = stored(4, &p);
        let got = decode_credentials(&bytes).ok().map(|c| {
            (
                c.installer_pin.alg,
                c.installer_pin.iterations,
                c.installer_pin.salt,
                c.installer_pin.hash,
            )
        });
        let valid = alg == 1 && (1_000..=100_000).contains(&iterations);
        assert_eq!(got, valid.then_some((alg, iterations, salt, hash)));
        check(RecordKey::Credentials, &bytes);
        got.is_some()
    });
    assert!(
        decoded >= 5_000,
        "only {decoded} credentials records decoded"
    );
    assert!(decoded < CASES);
}

// ---- system ----

type SystemFields = (u32, String, String, String, String, Vec<String>);

fn extra_names() -> impl Strategy<Value = Vec<String>> {
    let name = prop_oneof![
        6 => "[a-z0-9]{1,8}(\\.[a-z0-9]{1,8}){0,3}",
        1 => Just("localhost".to_string()),
        1 => "[a-z0-9]{1,8}\\.(local|localhost)",
        1 => "[a-zA-Z0-9.-]{0,70}",
        1 => "[0-9]{1,3}\\.[0-9]{1,3}\\.[0-9]{1,3}\\.[0-9]{1,3}",
    ];
    prop_oneof![3 => prop::collection::vec(name.clone(), 0..=4), 1 => prop::collection::vec(name, 0..=5)]
}

fn system_fields() -> impl Strategy<Value = SystemFields> {
    (
        near_u32(100_000, 260_000),
        prop_oneof![
            6 => "[a-z0-9][a-z0-9-]{0,31}",
            1 => Just("localhost".to_string()),
            1 => "[a-zA-Z0-9.-]{0,34}",
            1 => any::<String>(),
        ],
        prop_oneof![6 => "[ -~]{0,32}", 1 => "[\\x00-\\x7f]{0,33}", 1 => "\\PC{0,12}"],
        prop_oneof![4 => Just(String::new()), 4 => "[ -~]{8,63}", 1 => "[ -~]{0,64}", 1 => "\\PC{0,20}"],
        prop_oneof![
            3 => Just(String::new()),
            3 => "[a-z0-9]{1,10}(\\.[a-z0-9]{1,10}){0,3}",
            2 => "[0-9]{1,3}\\.[0-9]{1,3}\\.[0-9]{1,3}\\.[0-9]{1,3}",
            1 => "[a-z0-9.-]{0,70}",
        ],
        extra_names(),
    )
}

#[test]
fn system_records_with_arbitrary_fields() {
    let dropped = Cell::new(0u32);
    let decoded = count_cases(system_fields(), |(mv, host, ssid, psk, sntp, extra)| {
        let refs: Vec<&str> = extra.iter().map(String::as_str).collect();
        let bytes = stored(
            3,
            &system_payload_with(mv, &host, &ssid, &psk, &sntp, &refs),
        );
        check(RecordKey::System, &bytes);
        let got = decode_system(&bytes);
        if let Ok(s) = &got {
            // The list is kept whole when every name follows the rule, else emptied.
            let all_ok = extra.iter().all(|n| host_name_oracle(n));
            let kept: Vec<&str> = s.extra_host_names.iter().map(|n| n.as_str()).collect();
            assert_eq!(kept, if all_ok { refs.clone() } else { Vec::new() });
            assert_eq!(s.extra_host_names_dropped, !all_ok);
            assert!(!s.voltage_lost);
            if !all_ok {
                dropped.set(dropped.get() + 1);
            }
            // What decodes is exactly what was encoded.
            assert_eq!(
                (
                    s.nominal_voltage_mv,
                    s.hostname.as_str(),
                    s.wifi_ssid.as_str(),
                    s.sntp_server.as_str()
                ),
                (mv, host.as_str(), ssid.as_str(), sntp.as_str())
            );
            assert_eq!(s.wifi_psk.expose(), psk.as_bytes());
        }
        got.is_ok()
    });
    assert!(decoded >= 1_000, "only {decoded} system records decoded");
    assert!(dropped.get() >= 100, "only {} lists dropped", dropped.get());
    assert!(decoded < CASES);
}

// ---- optional entries ----

/// A record of `key` with room for entries.
fn without_entries(key: RecordKey) -> Vec<u8> {
    match key {
        RecordKey::User => golden("user_80.bin"),
        RecordKey::Installer => golden("installer_80.bin"),
        RecordKey::System => golden("system_80.bin"),
        RecordKey::Credentials => golden("credentials_80.bin"),
        RecordKey::Provisioning => golden("provisioning_80.bin"),
        RecordKey::Energy => golden("energy_80.bin"),
        // The golden record is the largest one.
        RecordKey::Mqtt => mqtt_bytes(&MqttFields::BASIC),
        RecordKey::Vehicle => golden("vehicle_80.bin"),
        // Full to its largest: no room for an entry.
        RecordKey::Rfid => golden("rfid_80.bin"),
        RecordKey::InputToken => golden("input_token_80.bin"),
    }
}

/// Each kind, and the version 0x81 of the two that have one (m3-http-inputs D3).
fn records_without_entries() -> Vec<Vec<u8>> {
    let mut records: Vec<Vec<u8>> = KEYS.map(without_entries).to_vec();
    // The limit, battery and solar power over HTTP: the basic settings have no topic of theirs.
    records.push(with_http_inputs(
        &without_entries(RecordKey::Mqtt),
        0b1110_0000,
    ));
    records.push(golden("vehicle_81.bin"));
    records.push(with_overrun(
        &without_entries(RecordKey::Mqtt),
        0,
        "meter/overrun",
        15,
    ));
    records
}

/// What follows the fixed part: mostly entries in order, sometimes shuffled or with one byte
/// changed, sometimes anything.
fn entries() -> impl Strategy<Value = Vec<u8>> {
    let value = prop::collection::vec(any::<u8>(), 0..40);
    let ordered = prop_oneof![4 => Just(true), 1 => Just(false)];
    let change = (any::<prop::sample::Index>(), any::<u8>());
    let change = prop_oneof![3 => Just(None), 1 => change.prop_map(Some)];
    let written = (
        prop::collection::vec((any::<u8>(), value), 0..5),
        ordered,
        change,
    )
        .prop_map(|(mut entries, ordered, change)| {
            if ordered {
                entries.sort_by_key(|(number, _)| *number);
                entries.dedup_by_key(|(number, _)| *number);
            }
            let mut bytes: Vec<u8> = entries.iter().flat_map(|(n, v)| entry(*n, v)).collect();
            if let Some((at, byte)) = change.filter(|_| !bytes.is_empty()) {
                let at = at.index(bytes.len());
                bytes[at] = byte;
            }
            bytes
        });
    prop_oneof![4 => written, 1 => prop::collection::vec(any::<u8>(), 0..60)]
}

/// The numbers of well-formed entries, read without the crate's code; `None` when malformed.
fn numbers_oracle(mut bytes: &[u8]) -> Option<Vec<u8>> {
    let mut numbers = Vec::new();
    while !bytes.is_empty() {
        let (header, rest) = bytes.split_at_checked(3)?;
        let len = usize::from(header[1]) + 256 * usize::from(header[2]);
        numbers.push(header[0]);
        bytes = rest.get(len..)?;
    }
    let ascend = numbers.first() != Some(&0) && numbers.windows(2).all(|w| w[0] < w[1]);
    ascend.then_some(numbers)
}

/// evolve-nvs-config I2: a record of every kind followed by arbitrary entries, its CRC valid. Entries
/// that this image does not know change nothing and are gone from the next write; malformed ones
/// make the record unreadable. The entries that this image knows have their own tests (1 of the
/// user record below, 2 in `schedule.rs`, 3 in `records.rs`, 1 of the credentials, 1 to 9 of the
/// system record in `records.rs`, 1 of the energy record in `energy_record.rs`, 1 of the MQTT record in
/// `mqtt.rs`): left out here, as each new one must be.
#[test]
fn scenario_arbitrary_entries_after_every_kind() {
    let malformed = Cell::new(0u32);
    let bases = prop::sample::select(records_without_entries());
    let skipped = count_cases((bases, entries()), |(base, entries)| {
        let key = RecordKey::from_u8(base[0]).expect("a kind");
        let bytes = envelope(base[0], base[1], &[payload_of(&base), &entries].concat());
        check(key, &bytes);
        let got = decode(key, &bytes);
        let numbers = numbers_oracle(&entries).filter(|_| bytes.len() <= MAX_RECORD_LEN);
        let known: &[u8] = match key {
            RecordKey::User => &[1, 2, 3],
            RecordKey::Mqtt => &[1],
            RecordKey::System => &[1, 2, 3, 4, 5, 6, 7, 8, 9],
            RecordKey::Credentials | RecordKey::Energy => &[1],
            _ => &[],
        };
        if numbers.iter().flatten().any(|n| known.contains(n)) {
            return false;
        }
        let Some(numbers) = numbers else {
            assert!(got.is_err(), "{key:?} {entries:?}");
            malformed.set(malformed.get() + 1);
            return false;
        };
        let again = encode(&got.expect("the entries are skipped")).expect("still valid");
        assert_eq!(again.as_slice(), base, "{key:?} {entries:?}");
        !numbers.is_empty()
    });
    assert!(skipped >= 2_000, "only {skipped} records with entries");
    let m = malformed.get();
    assert!(m >= 1_000, "only {m} records with malformed entries");
}

// ---- the vehicle record and its limit (m3-vehicle-data 2.1) ----

/// A topic, often valid, sometimes one of a few so that two are equal.
fn vehicle_topic() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "[a-z]{1,8}/[a-z]{1,8}",
        2 => prop::sample::select(vec!["", "car/soc", "car/range"]).prop_map(String::from),
        1 => "[a-z/+#$]{0,8}",
        1 => "[a-z]{50,54}",
    ]
}

fn vehicle_topics() -> impl Strategy<Value = [String; 4]> {
    prop::array::uniform4(vehicle_topic())
}

/// The rule of a measurement topic, stated without the crate's code.
fn topics_oracle(topics: &[String; 4]) -> bool {
    topics.iter().enumerate().all(|(n, t)| {
        t.is_empty()
            || t.len() <= 52
                && !t.contains(['+', '#', '\0'])
                && !t.starts_with(['$', '/'])
                && !t.ends_with('/')
                && !topics[..n].contains(t)
    })
}

#[test]
fn scenario_arbitrary_vehicle_records() {
    // `None`: of the first version, without HTTP inputs.
    let mask = prop_oneof![
        2 => Just(None),
        2 => (0u8..16).prop_map(Some),
        1 => any::<u8>().prop_map(Some),
    ];
    let over_http = Cell::new(0u32);
    let fields = (vehicle_topics(), 0u8..3, mask, any::<bool>());
    let decoded = count_cases(fields, |(mut topics, unit, mask, one_source)| {
        if one_source {
            for (n, topic) in topics.iter_mut().enumerate() {
                if mask.unwrap_or(0) & (1 << n) != 0 {
                    topic.clear();
                }
            }
        }
        let refs = topics.each_ref().map(String::as_str);
        let mut bytes = vehicle_bytes(refs, unit);
        if let Some(mask) = mask {
            bytes = with_http_inputs(&bytes, mask);
        }
        check(RecordKey::Vehicle, &bytes);
        let got = decode_vehicle(&bytes);
        let mask = mask.unwrap_or(0);
        let one_source =
            (0..8).all(|n| mask & (1 << n) == 0 || topics.get(n).is_some_and(String::is_empty));
        let valid = unit < 2 && topics_oracle(&topics) && one_source;
        assert_eq!(got.is_ok(), valid, "{topics:?} {unit} {mask:#x}");
        if let Ok(v) = &got {
            assert_eq!(v.topics().map(|(_, t)| t), refs);
            assert_eq!(v.range_unit.as_str(), ["km", "mi"][usize::from(unit)]);
            assert_eq!(v.http_inputs, mask);
            over_http.set(over_http.get() + u32::from(mask != 0));
        }
        valid
    });
    let n = over_http.get();
    assert!(n >= 100, "only {n} records with an HTTP input decoded");
    assert!(decoded >= 1_000, "only {decoded} vehicle records decoded");
    assert!(decoded < CASES);
}

/// Arbitrary bytes as the value of the entry 1 of a user record, or its fields near their bounds: a
/// limit in range, or the whole record is unreadable, whatever limit its fixed part holds.
#[test]
fn scenario_arbitrary_vehicle_limits() {
    let target = prop_oneof![near_u32(1, 100), near_u32(10, 1_000), any::<u32>(),];
    let fields = (0u8..4, target, any::<bool>(), any::<bool>());
    let decoded = count_cases((fields, any::<bool>()), |(fields, fixed)| {
        let (kind, target, reached, with_car) = fields;
        let record = if fixed {
            user_limit_bytes(1, 16_000, (0, 7_200, 60, false))
        } else {
            user_bytes(true, 16_000, None)
        };
        let bytes = with_entries(&record, &car_limit_entry(fields));
        check(RecordKey::User, &bytes);
        let value = match kind {
            0 if (1..=100).contains(&target) => Some(LimitValue::SocPct(target)),
            1 if (10..=1_000).contains(&target) => Some(LimitValue::RangeKm(target)),
            2 if (10..=1_000).contains(&target) => Some(LimitValue::RangeMi(target)),
            _ => None,
        };
        let expected = value.map(|value| match fixed {
            true => (LimitValue::DurationS(7_200), 60, false),
            false => (value, u32::from(with_car), reached),
        });
        let got = decode_user_record(&bytes).ok();
        let limit = got.map(|u| u.limit.expect("a limit"));
        assert_eq!(limit.map(|l| (l.value, l.from, l.reached)), expected);
        value.is_some()
    });
    assert!(decoded >= 1_000, "only {decoded} limits decoded");
    assert!(decoded < CASES);

    let bytes = prop::collection::vec(any::<u8>(), 0..12);
    count_cases(bytes, |value| {
        let record = user_bytes(true, 16_000, None);
        check(RecordKey::User, &with_entries(&record, &entry(1, &value)));
        false
    });
}

// ---- whole envelopes ----

/// The payload of any kind, or raw bytes.
fn payload() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(), 0..=1024),
        user_fields().prop_map(|f| user_record_payload(&f)),
        (user_fields(), prop::collection::vec(any::<u8>(), 0..60)).prop_map(|(f, tail)| {
            // No session limit, then a schedule that is on with one slot, then anything.
            let mut p = user_payload(&f);
            p.extend([0, 1, 1, 127, 0, 60]);
            p.extend(tail);
            p
        }),
        near_u32(6_000, 80_000).prop_map(|ma| payload_of(&installer_bytes(ma)).to_vec()),
        system_fields().prop_map(|(mv, h, s, p, n, x)| {
            let refs: Vec<&str> = x.iter().map(String::as_str).collect();
            system_payload_with(mv, &h, &s, &p, &n, &refs)
        }),
        (vehicle_topics(), 0u8..3).prop_map(|(topics, unit)| {
            vehicle_payload(topics.each_ref().map(String::as_str), unit)
        }),
        // Of the MQTT and vehicle kinds with their HTTP inputs, then anything.
        (
            prop::sample::select(vec![
                payload_of(&mqtt_bytes(&MqttFields::BASIC)).to_vec(),
                vehicle_payload(["", "car/range", "", ""], 0),
            ]),
            prop::collection::vec(any::<u8>(), 0..8)
        )
            .prop_map(|(fixed, tail)| [fixed, tail].concat()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(CASES))]

    /// Spec "Arbitrary stored bytes", part 1: raw bytes as each key.
    #[test]
    fn scenario_arbitrary_stored_bytes(bytes in prop::collection::vec(any::<u8>(), 0..=1024)) {
        for key in KEYS {
            check(key, &bytes);
        }
    }

    /// Part 2: envelopes with a valid CRC, any key byte, any version, any payload.
    #[test]
    fn scenario_arbitrary_stored_bytes_with_valid_crc(
        key_byte in prop_oneof![1u8..=10, any::<u8>()],
        version in prop_oneof![3 => Just(0x80u8), 2 => Just(0x81u8), 2 => Just(0x82u8), 1 => any::<u8>()],
        payload in payload(),
    ) {
        let bytes = envelope(key_byte, version, &payload);
        for key in KEYS {
            check(key, &bytes);
        }
    }

    /// Spec "Arbitrary datagram": total, and an accepted sample is always plausible.
    #[test]
    fn scenario_arbitrary_datagram(
        bytes in prop::collection::vec(any::<u8>(), 0..=1500),
        sent in 0u64..10_000,
        rtt in 0u64..10_000,
        build in prop_oneof![Just(1_767_225_600u64), any::<u64>()],
    ) {
        let nonce = [7u8; 8];
        let _: Result<_, Refusal> = parse_reply(&bytes, nonce, sent, sent + rtt, build);
        // Echo the nonce so the later checks run too.
        let mut b = bytes.clone();
        if b.len() >= 48 {
            b[24..32].copy_from_slice(&nonce);
            b[0] = (b[0] & 0xF8) | 4;
            if let Ok(s) = parse_reply(&b, nonce, sent, sent + rtt, build) {
                let floor = build.max(1_767_225_600);
                prop_assert!(s.unix_s() >= floor);
                prop_assert!(s.unix_s() - floor <= 631_152_000 + 1);
            }
        }
    }
}

/// Guards the oracle itself: the checks above must run on records that do decode.
#[test]
fn oracle_runs_on_valid_records() {
    for (name, key) in [
        ("user_80.bin", RecordKey::User),
        ("installer_80.bin", RecordKey::Installer),
        ("system_80.bin", RecordKey::System),
        ("credentials_80.bin", RecordKey::Credentials),
        ("provisioning_80.bin", RecordKey::Provisioning),
        ("energy_80.bin", RecordKey::Energy),
        ("mqtt_80.bin", RecordKey::Mqtt),
        ("vehicle_80.bin", RecordKey::Vehicle),
        ("mqtt_81.bin", RecordKey::Mqtt),
        ("vehicle_81.bin", RecordKey::Vehicle),
        ("input_token_80.bin", RecordKey::InputToken),
    ] {
        let rec = decode(key, &golden(name)).unwrap();
        assert_valid(&rec);
    }
}
