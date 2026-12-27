//! `m1-web-ui` task 2.5: the scan route's access check and the pure reply builder (A8, D10), L1.
use api::error::ApiError;
use api::render;
use api::route::{dispatch, Call, InstallerCall};
use api::wifi_scan::{admit, build_reply, render_reply, ScanRecord, MAX_NETWORKS, SCAN_BUF};
use proptest::prelude::*;

use crate::installer::Rig;
use crate::samples::{exchange, request, write, POLICY};

const PATH: &str = "/api/v1/installer/wifi-scan";

fn rec(ssid: &[u8], rssi_dbm: i8) -> ScanRecord<'_> {
    ScanRecord {
        ssid,
        rssi_dbm,
        open: false,
    }
}

fn names<'a>(records: &[ScanRecord<'a>]) -> Vec<&'a str> {
    build_reply(records)
        .networks
        .iter()
        .map(|n| n.ssid)
        .collect()
}

/// Characters of Unicode category Cf that an SSID must not carry: the zero-width and directional
/// marks, the bidi embeddings, overrides and isolates, the invisible operators and the BOM.
const FORMAT_CHARS: [char; 32] = [
    '\u{00AD}', '\u{061C}', '\u{180E}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{200E}', '\u{200F}',
    '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2060}', '\u{2061}', '\u{2062}',
    '\u{2063}', '\u{2064}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{206A}', '\u{206B}',
    '\u{206C}', '\u{206D}', '\u{206E}', '\u{206F}', '\u{FEFF}', '\u{FFF9}', '\u{FFFA}', '\u{FFFB}',
];

fn has_format_char(s: &str) -> bool {
    s.chars().any(|c| FORMAT_CHARS.contains(&c))
}

#[test]
fn scenario_hostile_ssid() {
    // Bidi and format characters hide or reorder text around them: none of these is listed.
    let mut with_format: Vec<String> = FORMAT_CHARS.iter().map(|c| format!("ho{c}me")).collect();
    with_format.push("\u{202E}evil".to_string());
    with_format.push("evil\u{2066}".to_string());
    let format_records: Vec<ScanRecord<'_>> =
        with_format.iter().map(|s| rec(s.as_bytes(), -20)).collect();
    assert!(names(&format_records).is_empty());
    let records = [
        rec(b"home", -50),
        rec(b"bad\x07bell", -40),
        rec(b"nul\x00byte", -41),
        rec(b"\xff\xfe", -42),
        rec(b"\xc2\x85c1", -43),
        rec(b"", -44),
        rec(&[b'x'; 33], -45),
        rec(b"tab\there", -46),
        rec(b"del\x7f", -47),
        rec("caf\u{e9} \u{1f4f6}".as_bytes(), -60),
    ];
    assert_eq!(names(&records), ["home", "caf\u{e9} \u{1f4f6}"]);
    let ex = exchange(|b| render::json(200, &build_reply(&records), b));
    assert_eq!(
        ex.body,
        r#"{"networks":[{"ssid":"home","rssi_dbm":-50,"open":false},{"ssid":"café 📶","rssi_dbm":-60,"open":false}]}"#
    );
    write("WifiScanReply", "hostile_ssid_filtered", &ex);
}

#[test]
fn duplicates_keep_the_strongest_and_the_list_is_sorted_and_cut_at_12() {
    let owned: Vec<(String, i8)> = (0..30).map(|i| (format!("net{i:02}"), -90 + i)).collect();
    let mut records: Vec<ScanRecord<'_>> =
        owned.iter().map(|(s, r)| rec(s.as_bytes(), *r)).collect();
    // A weaker and a stronger duplicate of two entries.
    records.push(rec(b"net29", -100));
    records.push(rec(b"net00", -10));
    let reply = build_reply(&records);
    assert_eq!(reply.networks.len(), MAX_NETWORKS);
    assert_eq!(reply.networks[0].ssid, "net00");
    assert_eq!(reply.networks[0].rssi_dbm, -10);
    assert_eq!(reply.networks[1].ssid, "net29");
    assert_eq!(reply.networks[1].rssi_dbm, -61);
    assert!(reply
        .networks
        .windows(2)
        .all(|w| w[0].rssi_dbm >= w[1].rssi_dbm));
    // The weakest kept is the 12th strongest of the 30 distinct SSIDs.
    assert_eq!(reply.networks[MAX_NETWORKS - 1].ssid, "net19");
}

#[test]
fn the_open_flag_is_the_strongest_entrys() {
    let records = [
        ScanRecord {
            ssid: b"x",
            rssi_dbm: -80,
            open: true,
        },
        ScanRecord {
            ssid: b"x",
            rssi_dbm: -50,
            open: false,
        },
    ];
    let reply = build_reply(&records);
    assert_eq!(reply.networks.len(), 1);
    assert!(!reply.networks[0].open);
}

#[test]
fn scenario_no_session() {
    let mut rig = Rig::new(Some(32_000), None);
    let now = rig.now();
    // No Authorization header, then a token that was never issued.
    for header in [None, Some(&b"Bearer 00000000000000000000000000000000"[..])] {
        let req = api::route::Request {
            authorization: header,
            ..request("POST", PATH, "{}")
        };
        let Ok(Call::Installer(InstallerCall::WifiScan(gated), _)) = dispatch(&POLICY, &req) else {
            panic!("not the scan route")
        };
        assert_eq!(
            admit(&mut rig.auth, gated, header, now).map(|_| ()),
            Err(ApiError::Unauthorized)
        );
    }
    // With a session the same request is admitted.
    let header = rig.authorization();
    let req = api::route::Request {
        authorization: Some(&header),
        ..request("POST", PATH, "{}")
    };
    let Ok(Call::Installer(InstallerCall::WifiScan(gated), _)) = dispatch(&POLICY, &req) else {
        panic!("not the scan route")
    };
    assert!(admit(&mut rig.auth, gated, Some(&header), now).is_ok());
    // The body is read only after access control: a bad body with a session is 400.
    let req = api::route::Request {
        authorization: Some(&header),
        ..request("POST", PATH, r#"{"x":1}"#)
    };
    let Ok(Call::Installer(InstallerCall::WifiScan(gated), _)) = dispatch(&POLICY, &req) else {
        panic!("not the scan route")
    };
    assert_eq!(
        admit(&mut rig.auth, gated, Some(&header), now).map(|_| ()),
        Err(ApiError::InvalidBody)
    );
}

fn record_bytes() -> impl Strategy<Value = (Vec<u8>, i8, bool)> {
    let ssid = prop_oneof![
        // Mostly short names from a small alphabet, so that duplicates are common.
        proptest::collection::vec(
            prop_oneof![Just(b'a'), Just(b'b'), Just(b'"'), Just(b'\\')],
            0..4
        ),
        proptest::collection::vec(any::<u8>(), 0..40),
        proptest::collection::vec(prop_oneof![Just(b'"'), Just(b'\\')], 32..=32),
        // A name with one format character in it.
        (0..FORMAT_CHARS.len(), 0..3usize).prop_map(|(i, at)| {
            let mut name = String::from("ab");
            name.insert(at.min(name.len()), FORMAT_CHARS[i]);
            name.into_bytes()
        }),
    ];
    (ssid, any::<i8>(), any::<bool>())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// F-I3: for any input of up to 64 records the reply fits its buffer, holds at most 12
    /// entries, none of them a filtered SSID, one per SSID, and matches the straightforward
    /// "filter, keep the strongest per SSID, sort, take 12" model.
    #[test]
    fn scenario_hostile_scan_results_never_reach_the_reply(
        raw in proptest::collection::vec(record_bytes(), 0..=64)
    ) {
        let records: Vec<ScanRecord<'_>> = raw
            .iter()
            .map(|(s, r, o)| ScanRecord { ssid: s, rssi_dbm: *r, open: *o })
            .collect();
        let reply = build_reply(&records);
        let mut buf = [0u8; SCAN_BUF];
        let len = render::json(200, &reply, &mut buf).expect("fits SCAN_BUF").len;
        prop_assert!(len <= SCAN_BUF);
        prop_assert!(reply.networks.len() <= MAX_NETWORKS);
        prop_assert!(reply.networks.iter().all(|n| (-127..=0).contains(&n.rssi_dbm)));
        let body = std::str::from_utf8(&buf[..len]).expect("UTF-8");
        prop_assert!(!body.bytes().any(|b| b < 0x20 || b == 0x7f));
        // The hand-written renderer the firmware uses writes the same bytes as serde does.
        let mut direct = [0u8; SCAN_BUF];
        let written = render_reply(reply.networks.iter().copied(), &mut direct).expect("fits SCAN_BUF");
        prop_assert_eq!(written.status, 200);
        prop_assert_eq!(&direct[..written.len], &buf[..len]);

        // The model.
        let mut best: std::collections::BTreeMap<&str, (i8, bool)> = Default::default();
        for r in &records {
            let Ok(s) = std::str::from_utf8(r.ssid) else { continue };
            if s.is_empty()
                || r.ssid.len() > 32
                || s.chars().any(char::is_control)
                || has_format_char(s)
            {
                continue;
            }
            let rssi = r.rssi_dbm.clamp(-127, 0);
            let e = best.entry(s).or_insert((rssi, r.open));
            if rssi > e.0 {
                *e = (rssi, r.open);
            }
        }
        let mut model: Vec<(&str, i8, bool)> = best.into_iter().map(|(s, (r, o))| (s, r, o)).collect();
        model.sort_by_key(|(s, r, _)| (std::cmp::Reverse(*r), *s));
        model.truncate(MAX_NETWORKS);
        let got: Vec<(&str, i8, bool)> =
            reply.networks.iter().map(|n| (n.ssid, n.rssi_dbm, n.open)).collect();
        prop_assert_eq!(got, model);
    }
}

#[test]
fn the_hand_written_renderer_refuses_a_small_buffer_and_never_panics() {
    let records = [rec(b"home", -50), rec(b"say \"hi\\", 0), rec(b"x", -127)];
    let reply = build_reply(&records);
    let mut full = [0u8; SCAN_BUF];
    let len = render_reply(reply.networks.iter().copied(), &mut full)
        .unwrap()
        .len;
    assert_eq!(
        std::str::from_utf8(&full[..len]).unwrap(),
        r#"{"networks":[{"ssid":"say \"hi\\","rssi_dbm":0,"open":false},{"ssid":"home","rssi_dbm":-50,"open":false},{"ssid":"x","rssi_dbm":-127,"open":false}]}"#
    );
    for size in 0..len {
        let mut small = vec![0u8; size];
        assert_eq!(
            render_reply(reply.networks.iter().copied(), &mut small).map(|r| r.len),
            Err(api::render::BufferFull),
            "{size} B"
        );
    }
}
