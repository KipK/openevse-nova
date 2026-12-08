mod common;

use common::*;
use config::clock::{parse_reply, Refusal};
use config::{decode, encode, Record, RecordKey, MAX_RECORD_LEN};
use evse_core::charger::Mode;
use proptest::prelude::*;

const KEYS: [RecordKey; 4] = RecordKey::ALL;

/// Whatever decodes must be inside every D3 range, and must re-encode to a record that
/// decodes to the same value (so no accepted value is unrepresentable).
fn assert_valid(rec: &Record) {
    match rec {
        Record::User(u) => {
            assert!((6_000..=80_000).contains(&u.permanent_ma));
            assert!(matches!(u.mode, Mode::Normal | Mode::Off));
            if let Some(t) = u.temporary {
                assert!((6_000..=80_000).contains(&t.limit_ma));
                assert!(t.set_at_unix_s >= 1_767_225_600);
                let d = t.until_unix_s - t.set_at_unix_s;
                assert!((60..=86_400).contains(&d));
            }
        }
        Record::Installer(i) => assert!((6_000..=80_000).contains(&i.max_current_ma)),
        Record::System(s) => {
            assert!((100_000..=260_000).contains(&s.nominal_voltage_mv));
            assert!((1..=32).contains(&s.hostname.len()));
            assert!(s.wifi_ssid.len() <= 32);
            let psk = s.wifi_psk.expose();
            assert!(psk.is_empty() || (8..=63).contains(&psk.len()));
            assert!(psk.iter().all(|b| (0x20..=0x7e).contains(b)));
            assert!(s.sntp_server.len() <= 64);
        }
        Record::Credentials(c) => {
            assert_eq!(c.installer_pin.alg, 1);
            assert!((1_000..=1_000_000).contains(&c.installer_pin.iterations));
        }
    }
    let bytes = encode(rec).expect("a decoded record re-encodes");
    assert!(bytes.len() <= MAX_RECORD_LEN);
    assert_eq!(decode(rec.key(), &bytes).as_ref(), Ok(rec));
}

fn check(key: RecordKey, bytes: &[u8]) {
    if let Ok(rec) = decode(key, bytes) {
        assert_eq!(rec.key(), key);
        assert_valid(&rec);
    }
}

/// Payloads biased towards parsable shapes: random bytes rarely get past the CRC and the
/// first varint, so mix in valid-looking prefixes.
fn payload() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(), 0..=250),
        (
            any::<u64>(),
            any::<u64>(),
            prop::collection::vec(any::<u8>(), 0..=40)
        )
            .prop_map(|(a, b, tail)| {
                let mut p = varint(a % 3);
                p.extend(varint(b % 200_000));
                p.extend(tail);
                p
            }),
        (
            any::<u32>(),
            "[ -~]{0,40}",
            "[ -~]{0,40}",
            "[ -~]{0,70}",
            "[a-z0-9.-]{0,70}"
        )
            .prop_map(|(mv, h, s, p, n)| system_payload(mv % 300_000, &h, &s, &p, &n)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// Spec "Arbitrary stored bytes", part 1: raw bytes as each key.
    #[test]
    fn scenario_arbitrary_stored_bytes(bytes in prop::collection::vec(any::<u8>(), 0..=512)) {
        for key in KEYS {
            check(key, &bytes);
        }
    }

    /// Part 2: envelopes with a valid CRC, any key byte, any version, arbitrary payload.
    #[test]
    fn scenario_arbitrary_stored_bytes_with_valid_crc(
        key_byte in prop_oneof![1u8..=4, any::<u8>()],
        version in prop_oneof![0u8..=3, any::<u8>()],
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
        ("user_v1_off_12000.bin", RecordKey::User),
        ("user_v1_temporary.bin", RecordKey::User),
        ("installer_v1_32000.bin", RecordKey::Installer),
        ("system_v1.bin", RecordKey::System),
        ("credentials_v1.bin", RecordKey::Credentials),
    ] {
        let rec = decode(key, &golden(name)).unwrap();
        assert_valid(&rec);
    }
}
