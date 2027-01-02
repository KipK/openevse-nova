//! Spec `language-packs` and `local-api`, task 2.3: one test per refusal and bound of the design.

use std::vec::Vec;

use evse_core::charger::{ChargeStatus, Charger, ChargerConfig, LinkStatus, UserSettings};
use evse_core::charger::{Command, Mode};
use proptest::prelude::*;

use super::*;
use crate::firmware_update::site::PackRange;
use crate::state::{Snapshot, SNAPSHOT_MAX_AGE_MS};

const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[],
    extra_host_names: &[],
};
const SEEN_AT: u64 = 100_000;

fn request<'a>(method: &'a str, path: &'a str) -> Request<'a> {
    Request {
        method: method.as_bytes(),
        path: path.as_bytes(),
        query: b"",
        host: Some(b"nova-a1b2c3.local"),
        origin: None,
        content_type: None,
        authorization: None,
        websocket_upgrade: false,
        body: b"",
    }
}

#[test]
fn scenario_routes_without_a_body_or_a_content_type() {
    for (method, asked) in [
        ("GET", Asked::Read(PackCode::De)),
        ("PUT", Asked::Add(PackCode::De)),
        ("DELETE", Asked::Remove(PackCode::De)),
    ] {
        let req = request(method, "/api/v1/languages/de");
        assert!(is_language(req.path));
        assert_eq!(parse(&POLICY, &req), Ok(asked));
    }
    assert!(!is_language(b"/api/v1/info"));
}

#[test]
fn scenario_unknown_language_and_other_refusals_of_the_route() {
    for path in [
        "/api/v1/languages/xx",
        "/api/v1/languages/en",
        "/api/v1/languages/",
        "/api/v1/languages/de/",
        "/api/v1/languages/DE",
        "/api/v1/languages/../de",
    ] {
        let req = request("PUT", path);
        assert_eq!(parse(&POLICY, &req), Err(ApiError::NotFound), "{path}");
    }
    let post = request("POST", "/api/v1/languages/de");
    assert_eq!(parse(&POLICY, &post), Err(ApiError::MethodNotAllowed));
    for method in ["PUT", "DELETE"] {
        let mut body = request(method, "/api/v1/languages/de");
        body.body = b"{}";
        assert_eq!(parse(&POLICY, &body), Err(ApiError::InvalidBody));
        body.body = &[b' '; 1025];
        assert_eq!(parse(&POLICY, &body), Err(ApiError::BodyTooLarge));
        let mut foreign = request(method, "/api/v1/languages/de");
        foreign.origin = Some(b"http://evil.example");
        assert_eq!(parse(&POLICY, &foreign), Err(ApiError::OriginRejected));
        let mut rebound = request(method, "/api/v1/languages/de");
        rebound.host = Some(b"evil.example");
        assert_eq!(parse(&POLICY, &rebound), Err(ApiError::OriginRejected));
    }
}

fn seen(status: ChargeStatus) -> Snapshot {
    let cfg = ChargerConfig::new(32_000);
    let charger = Charger::new(cfg, UserSettings::defaults(&cfg));
    let mut snapshot = Snapshot::read(&charger, SEEN_AT);
    snapshot.state.status = status;
    snapshot.state.link = LinkStatus::Up;
    snapshot
}

fn view(snapshot: &Snapshot, age_ms: u64) -> ChargerView<'_> {
    ChargerView {
        state: &snapshot.state,
        read_at_ms: snapshot.read_at_ms,
        now_ms: snapshot.read_at_ms + age_ms,
    }
}

const MEMORY: Memory = Memory {
    free_with_mqtt_bytes: 93_180,
    need_bytes: 17_300,
    reserve_bytes: 57_496,
};

fn unit<'a, 'v>(slots: &'a Slots) -> Unit<'a, 'v> {
    Unit {
        kept: Some(&[]),
        capacity: 3,
        clock_set: true,
        confirmed: true,
        mqtt_enabled: true,
        charger: None,
        slots,
        access_point: false,
        memory: MEMORY,
    }
}

fn verdict(unit: &Unit<'_, '_>, limit: &mut HourLimit, now_ms: u64) -> Result<(), ApiError> {
    admit_add(PackCode::Es, unit, limit, now_ms).map(|_| ())
}

/// The table "Ask" of the design: each refusal, and each one ahead of the next ones.
#[test]
fn the_refusals_come_in_the_order_of_the_design() {
    let slots = Slots::new();
    let charging = seen(ChargeStatus::Charging);
    let mut limit = HourLimit::new();
    for _ in 0..ADDITIONS_PER_HOUR {
        limit.admit(0).unwrap();
    }
    // Everything refuses at once; each step mends the first one.
    let mut u = unit(&slots);
    u.kept = Some(&[PackCode::Fr, PackCode::De, PackCode::It]);
    u.clock_set = false;
    u.confirmed = false;
    u.charger = Some(view(&charging, 0));
    u.access_point = true;
    let upload = slots.begin_upload();
    let refused = |u: &Unit<'_, '_>| verdict(u, &mut limit.clone(), 1000);
    assert_eq!(refused(&u), Err(ApiError::LanguagesFull));
    u.kept = Some(&[PackCode::Fr, PackCode::De]);
    assert_eq!(refused(&u), Err(ApiError::ClockNotSet));
    u.clock_set = true;
    assert_eq!(refused(&u), Err(ApiError::ImageNotConfirmed));
    u.confirmed = true;
    assert_eq!(refused(&u), Err(ApiError::ChargeInProgress));
    u.charger = None;
    assert_eq!(refused(&u), Err(ApiError::UpdateInProgress));
    drop(upload);
    assert_eq!(refused(&u), Err(ApiError::Busy));
    u.access_point = false;
    u.capacity = 0;
    assert_eq!(refused(&u), Err(ApiError::StorageError));
    u.capacity = 3;
    assert_eq!(
        refused(&u),
        Err(ApiError::TooSoon {
            retry_after_s: 3599
        })
    );
    assert_eq!(verdict(&u, &mut limit, HOUR_MS), Ok(()));
}

#[test]
fn scenario_language_replaced_with_three_kept() {
    let slots = Slots::new();
    let mut u = unit(&slots);
    u.kept = Some(&[PackCode::Fr, PackCode::Es, PackCode::It]);
    assert_eq!(verdict(&u, &mut HourLimit::new(), 0), Ok(()));
}

/// Scenario "All the languages on a 16 MB board": the room comes from the unit.
#[test]
fn a_unit_with_more_room_keeps_more() {
    let slots = Slots::new();
    let mut u = unit(&slots);
    let kept: Vec<PackCode> = PackCode::ALL
        .into_iter()
        .filter(|&code| code != PackCode::Es)
        .collect();
    u.kept = Some(&kept);
    let full = Err(ApiError::LanguagesFull);
    for (capacity, expected) in [
        (3, full),
        (PackCode::ALL.len() - 1, full),
        (PackCode::ALL.len(), Ok(())),
    ] {
        u.capacity = capacity;
        assert_eq!(
            verdict(&u, &mut HourLimit::new(), 0),
            expected,
            "{capacity}"
        );
    }
}

#[test]
fn scenario_two_at_once_a_reset_and_a_restart() {
    let slots = Slots::new();
    let mut limit = HourLimit::new();
    let first = admit_add(PackCode::Fr, &unit(&slots), &mut limit, 0).unwrap();
    assert_eq!(verdict(&unit(&slots), &mut limit, 0), Err(ApiError::Busy));
    assert_eq!(
        admit_remove(&slots, Some(&[]), true).map(|_| ()),
        Err(ApiError::Busy)
    );
    drop(first);
    assert!(admit_remove(&slots, Some(&[]), true).is_ok());
    assert_eq!(
        admit_remove(&slots, Some(&[]), false).map(|_| ()),
        Err(ApiError::StorageError)
    );
    // A factory reset holds its latch.
    let reset = slots.submit_exclusive(Command::SetMode(Mode::Off), 0);
    assert!(reset.is_some());
    assert_eq!(verdict(&unit(&slots), &mut limit, 0), Err(ApiError::Busy));
    drop(reset);
    slots.nova_restarts();
    assert_eq!(verdict(&unit(&slots), &mut limit, 0), Err(ApiError::Busy));
}

#[test]
fn scenario_low_memory() {
    let slots = Slots::new();
    let mut u = unit(&slots);
    let floor = MEMORY.need_bytes + MEMORY.reserve_bytes;
    u.memory.free_with_mqtt_bytes = floor;
    assert_eq!(verdict(&u, &mut HourLimit::new(), 0), Ok(()));
    u.memory.free_with_mqtt_bytes = floor - 1;
    assert_eq!(verdict(&u, &mut HourLimit::new(), 0), Err(ApiError::Busy));
    u.memory.need_bytes = u32::MAX;
    assert!(!u.memory.allows());
}

/// `language-packs` "Charge running" and "MQTT disabled".
#[test]
fn scenario_charge_running_with_and_without_mqtt() {
    let slots = Slots::new();
    let charging = seen(ChargeStatus::Charging);
    let mut u = unit(&slots);
    u.charger = Some(view(&charging, 0));
    let refused = Err(ApiError::ChargeInProgress);
    assert_eq!(verdict(&u, &mut HourLimit::new(), 0), refused);
    u.mqtt_enabled = false;
    assert_eq!(verdict(&u, &mut HourLimit::new(), 0), Ok(()));
    // A state that is old, or no charge: not refused, as an update.
    u.mqtt_enabled = true;
    u.charger = Some(view(&charging, SNAPSHOT_MAX_AGE_MS + 1));
    assert_eq!(verdict(&u, &mut HourLimit::new(), 0), Ok(()));
    let connected = seen(ChargeStatus::Connected);
    u.charger = Some(view(&connected, 0));
    assert_eq!(verdict(&u, &mut HourLimit::new(), 0), Ok(()));
}

/// `language-packs` "Charge that starts during the download", "Restart asked during a download",
/// "Silent site".
#[test]
fn what_ends_a_download() {
    let slots = Slots::new();
    let charging = seen(ChargeStatus::Charging);
    let charge = view(&charging, 0);
    let job = slots.begin_language().unwrap();
    let (_, download) = job.start(1000, true, None, || Some(())).unwrap();
    assert_eq!(download.check(1000, &slots, true, None), Ok(30_000));
    assert_eq!(download.check(30_999, &slots, true, None), Ok(1));
    let late = Err(DownloadFailure::Timeout.into());
    assert_eq!(download.check(31_000, &slots, true, None), late);
    assert_eq!(download.check(u64::MAX, &slots, true, None), late);
    assert_eq!(
        download.check(1000, &slots, true, Some(&charge)),
        Err(ApiError::ChargeInProgress)
    );
    assert_eq!(
        download.check(1000, &slots, false, Some(&charge)),
        Ok(30_000)
    );
    slots.nova_restarts();
    let busy = Err(ApiError::Busy);
    assert_eq!(download.check(1000, &slots, true, Some(&charge)), busy);

    let slots = Slots::new();
    let reset = slots.submit_exclusive(Command::SetMode(Mode::Off), 0);
    assert_eq!(download.check(1000, &slots, true, None), busy);
    drop(reset);
}

/// "the few calls left are made first": a restart waits for a language as long as it runs, and a
/// language that never ends holds it no longer than any store.
#[test]
fn a_restart_waits_for_a_language_within_its_bound() {
    use crate::reset::{after_log_flush, AfterFlush, RestartKind, SettleCheck, SettleWait};
    for (kind, bound_ms) in [
        (RestartKind::Requested, 10_000),
        (RestartKind::Unattended, 60_000),
    ] {
        let slots = Slots::new();
        let job = slots.begin_language().unwrap();
        slots.nova_restarts();
        let mut wait = SettleWait::new(kind, 1000);
        let mut check = |now| wait.check(now, false, || !slots.language_runs());
        assert!(matches!(check(1000), SettleCheck::CheckAgainIn(_)));
        assert!(matches!(
            check(999 + bound_ms),
            SettleCheck::CheckAgainIn(_)
        ));
        assert_eq!(check(1000 + bound_ms), SettleCheck::GaveUp);
        let settled = || !slots.language_runs();
        assert_eq!(after_log_flush(false, true, settled), AfterFlush::Reset);
        drop(job);
        assert_eq!(check(2000), SettleCheck::Settled);
        // None starts after it.
        assert!(slots.begin_language().is_err());
    }
}

/// One step: restart and reset, then the charge, then the token. Nothing takes the token past a
/// refusal.
#[test]
fn the_token_is_taken_only_once_nothing_refuses() {
    let charging = seen(ChargeStatus::Charging);
    let charge = view(&charging, 0);
    let slots = Slots::new();
    let job = slots.begin_language().unwrap();
    let mut taken = 0;
    let mut start = |mqtt, view, token: Option<()>| {
        let result = job.start(5000, mqtt, view, || {
            taken += 1;
            token
        });
        result.map(|(_, download)| download.check(5000, &slots, mqtt, None))
    };
    assert_eq!(
        start(true, Some(&charge), Some(())),
        Err(ApiError::ChargeInProgress)
    );
    assert_eq!(start(true, None, None), Err(ApiError::Busy));
    assert_eq!(
        start(false, Some(&charge), Some(())),
        Ok(Ok(DOWNLOAD_MAX_MS))
    );
    slots.nova_restarts();
    assert_eq!(start(true, Some(&charge), Some(())), Err(ApiError::Busy));
    assert_eq!(taken, 2);
}

/// `language-packs` "Memory taken meanwhile": not `busy`, which the page would ask again.
#[test]
fn scenario_memory_taken_meanwhile() {
    let floor = MEMORY.need_bytes + MEMORY.reserve_bytes;
    assert_eq!(MEMORY.after_cut(floor), Ok(()));
    let refused: Result<(), ApiError> = Err(DownloadFailure::Memory.into());
    assert_eq!(MEMORY.after_cut(floor - 1), refused);
    assert_eq!(DownloadFailure::Memory.reason(), "memory");
}

#[test]
fn packs_not_read_yet_are_busy_and_never_none() {
    let slots = Slots::new();
    let mut limit = HourLimit::new();
    let mut u = unit(&slots);
    u.kept = None;
    // Ahead of every other refusal, and not counted.
    u.clock_set = false;
    for _ in 0..20 {
        assert_eq!(verdict(&u, &mut limit, 0), Err(ApiError::Busy));
    }
    assert_eq!(
        admit_remove(&slots, None, false).map(|_| ()),
        Err(ApiError::Busy)
    );
    assert_eq!(packs_read(None::<u8>), Err(ApiError::Busy));
    assert_eq!(packs_read(Some(7)), Ok(7));
}

fn answered(range: PackRange, start: u32, etag: &str) -> Result<Option<u32>, DownloadFailure> {
    let head = std::format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Length: 4096\r\n\
         Content-Range: bytes {start}-{}/8192\r\n{etag}\r\n",
        start + 4095
    );
    let mut block = [0; 4096];
    block[..head.len()].copy_from_slice(head.as_bytes());
    range
        .answer(&mut block, head.len())
        .map(|answer| answer.map(|(_, etag)| etag))
}

/// `language-packs` "Pack republished during a download": the two versions have the same size.
#[test]
fn scenario_pack_republished_during_a_download() {
    let first = answered(PackRange::FIRST, 0, "ETag: \"65a1-2000\"\r\n")
        .unwrap()
        .unwrap();
    let next = PackRange::after(4096, 8192, first);
    assert_eq!(
        answered(next, 4096, "etag: \"65a1-2000\"\r\n"),
        Ok(Some(first))
    );
    for other in [
        "ETag: \"65a2-2000\"\r\n",
        "",
        "ETag: \"65a1-2000\"\r\nETag: \"65a1-2000\"\r\n",
    ] {
        assert_eq!(
            answered(next, 4096, other),
            Err(DownloadFailure::Http),
            "{other}"
        );
    }
    assert_eq!(
        answered(PackRange::FIRST, 0, ""),
        Err(DownloadFailure::Http)
    );
}

/// `language-packs` "Loop on the network": ten an hour, a sliding one.
#[test]
fn scenario_loop_on_the_network() {
    let mut limit = HourLimit::new();
    for i in 0..10 {
        assert_eq!(limit.admit(i * 1000), Ok(()));
    }
    let too_soon = |retry_after_s| Err(ApiError::TooSoon { retry_after_s });
    assert_eq!(limit.admit(10_000), too_soon(3590));
    assert_eq!(limit.admit(HOUR_MS - 1), too_soon(1));
    assert_eq!(limit.admit(HOUR_MS), Ok(()));
    assert_eq!(limit.admit(HOUR_MS), too_soon(1));
    assert_eq!(limit.admit(HOUR_MS + 1000), Ok(()));
}

#[test]
fn a_request_refused_at_the_admission_does_not_count() {
    let slots = Slots::new();
    let mut limit = HourLimit::new();
    let mut refused = unit(&slots);
    refused.access_point = true;
    for _ in 0..50 {
        assert_eq!(verdict(&refused, &mut limit, 0), Err(ApiError::Busy));
    }
    for _ in 0..10 {
        assert_eq!(verdict(&unit(&slots), &mut limit, 0), Ok(()));
    }
    // And a refusal by the bound holds no job.
    assert!(verdict(&unit(&slots), &mut limit, 0).is_err());
    assert!(slots.begin_language().is_ok());
}

proptest! {
    /// Never more than ten admissions within any hour.
    #[test]
    fn never_more_than_ten_in_an_hour(steps in prop::collection::vec(0..900_000u64, 1..200)) {
        let (mut limit, mut now, mut admitted) = (HourLimit::new(), 0, Vec::new());
        for step in steps {
            now += step;
            if limit.admit(now).is_ok() {
                admitted.push(now);
            }
        }
        for eleven in admitted.windows(11) {
            prop_assert!(eleven[10] - eleven[0] >= HOUR_MS);
        }
    }

    /// No request leads to another address than those of its version.
    #[test]
    fn no_build_gets_another_address(build in "\\PC{0,60}|v[0-9]{1,6}\\.[0-9]\\.[0-9](-beta\\.[0-9]{1,3})?(-dirty)?", n in 0..10u8) {
        let code = PackCode::from_number(n).unwrap();
        let request = PackRange::FIRST.request(&build, code);
        let text = core::str::from_utf8(&request).unwrap();
        let rest = text.strip_prefix("GET /openevse-nova/lang/").unwrap();
        let dir = rest.split('/').next().unwrap();
        let plain = |b: u8| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'.' || b == b'-';
        prop_assert!(dir == "main" || (dir == build && dir.bytes().all(plain)), "{dir}");
        let expected = std::format!(
            "GET /openevse-nova/lang/{dir}/{}.json.gz HTTP/1.1\r\nHost: kipk.github.io\r\n\
             Range: bytes=0-4095\r\n\r\n",
            code.code()
        );
        prop_assert_eq!(text, expected);
    }
}

/// `language-packs` "Address of a version".
#[test]
fn scenario_address_of_a_version() {
    for (build, dir) in [
        ("v1.3.0-beta.2", "v1.3.0-beta.2"),
        ("v1.2.0", "v1.2.0"),
        ("1a2b3c4", "main"),
        ("v1.2.0-dirty", "main"),
        ("v1.2.0-3-g1a2b3c4", "main"),
        ("", "main"),
    ] {
        let request = PackRange::FIRST.request(build, PackCode::Fr);
        let line = std::format!("GET /openevse-nova/lang/{dir}/fr.json.gz HTTP/1.1\r\n");
        assert!(request.starts_with(line.as_bytes()), "{build}");
    }
    // The longest request: the longest version, two offsets of ten digits.
    let longest = PackRange::after(u32::MAX - 4096, u32::MAX, u32::MAX)
        .request("v99999.99999.99999-beta.99", PackCode::Fr);
    assert!(longest.len() <= 142 && longest.ends_with(b"\r\n\r\n"));
}

/// `language-packs` "Not a pack".
#[test]
fn scenario_not_a_pack() {
    let http: Result<(), ApiError> = Err(DownloadFailure::Http.into());
    assert_eq!(accept_pack(28_608, &[0x1f, 0x8b, 8]), Ok(()));
    assert_eq!(accept_pack(28_609, &[0x1f, 0x8b, 8]), http);
    for start in [&b""[..], b"\x1f", b"<!DOCTYPE html>", b"{\"a\":1}"] {
        assert_eq!(accept_pack(100, start), http);
    }
}

#[test]
fn an_etag_names_the_pack() {
    assert_eq!(etag(0x1a2b, 4096).as_str(), "\"00001a2b-1000\"");
    assert_eq!(etag(u32::MAX, u32::MAX).as_str(), "\"ffffffff-ffffffff\"");
    assert!(crate::ui::if_none_match_matches(
        b"\"00001a2b-1000\"",
        &etag(0x1a2b, 4096)
    ));
}
