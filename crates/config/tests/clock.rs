use config::clock::{
    parse_reply, sntp_request, ClockStatus, Refusal, ReplyOutcome, SntpClient, REQUEST_LEN,
};

mod common;

const BUILD: u64 = 1_767_225_600; // 2026-01-01T00:00:00Z
const NONCE: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
const NTP_OFFSET: u64 = 2_208_988_800;

/// A well-formed server reply for `unix_s`, echoing `NONCE`.
fn reply(unix_s: u64, nonce: [u8; 8]) -> [u8; REQUEST_LEN] {
    let mut r = [0u8; REQUEST_LEN];
    r[0] = (4 << 3) | 4; // LI 0, VN 4, server
    r[1] = 2;
    r[24..32].copy_from_slice(&nonce);
    let ntp = (unix_s + NTP_OFFSET) as u32; // modulo 2^32
    r[40..44].copy_from_slice(&ntp.to_be_bytes());
    r
}

#[test]
fn request_layout() {
    let r = sntp_request(NONCE);
    assert_eq!(r[0], 0x23); // VN 4, mode 3
    assert_eq!(&r[40..48], &NONCE);
    assert!(r[1..40].iter().all(|b| *b == 0));
}

#[test]
fn valid_reply_is_accepted() {
    let t = BUILD + 1000;
    let s = parse_reply(&reply(t, NONCE), NONCE, 10_000, 10_040, BUILD).unwrap();
    assert_eq!(s.unix_s(), t);
    assert_eq!(s.unix_ms, t * 1000 + 20); // half the 40 ms round trip
}

#[test]
fn scenario_spoofed_reply() {
    let mut other = NONCE;
    other[7] ^= 1;
    assert_eq!(
        parse_reply(&reply(BUILD + 5, other), NONCE, 0, 10, BUILD),
        Err(Refusal::NonceMismatch)
    );
    // Through the client: ignored, clock unchanged.
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c.start_query(0, NONCE).unwrap();
    assert_eq!(
        c.on_reply(10, &reply(BUILD + 5, other)),
        ReplyOutcome::Refused(Refusal::NonceMismatch)
    );
    assert_eq!(c.status(10), ClockStatus::Unset);
    // The genuine reply still works afterwards.
    assert!(matches!(
        c.on_reply(20, &reply(BUILD + 5, NONCE)),
        ReplyOutcome::Accepted { .. }
    ));
}

#[test]
fn scenario_kiss_o_death() {
    let mut r = reply(BUILD + 5, NONCE);
    r[1] = 0;
    assert_eq!(
        parse_reply(&r, NONCE, 0, 10, BUILD),
        Err(Refusal::KissODeath)
    );
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c.start_query(0, NONCE).unwrap();
    assert_eq!(c.next_deadline_ms(), Some(30_000));
    assert_eq!(
        c.on_reply(100, &r),
        ReplyOutcome::Refused(Refusal::KissODeath)
    );
    assert_eq!(c.status(100), ClockStatus::Unset);
    assert!(c.next_deadline_ms().unwrap() >= 100 + 3_600_000);
    assert!(c.start_query(30_000, NONCE).is_none());
}

/// Real servers (ntpd, chrony) send "RATE"/"DENY" with leap indicator 3 and stratum 0:
/// the stratum is tested before the leap bits so the backoff applies.
#[test]
fn kiss_o_death_with_leap_indicator_3_is_a_kiss_o_death() {
    let mut r = reply(BUILD + 5, NONCE);
    r[0] |= 3 << 6;
    r[1] = 0;
    r[12..16].copy_from_slice(b"RATE");
    assert_eq!(
        parse_reply(&r, NONCE, 0, 10, BUILD),
        Err(Refusal::KissODeath)
    );
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c.start_query(0, NONCE).unwrap();
    assert_eq!(
        c.on_reply(100, &r),
        ReplyOutcome::Refused(Refusal::KissODeath)
    );
    assert!(c.next_deadline_ms().unwrap() >= 100 + 3_600_000);
    // Leap 3 with a valid stratum stays "unsynchronised".
    let mut u = reply(BUILD + 5, NONCE);
    u[0] |= 3 << 6;
    assert_eq!(
        parse_reply(&u, NONCE, 0, 10, BUILD),
        Err(Refusal::Unsynchronised)
    );
}

/// Regression (review item 1): a network flap or a server toggle used to reschedule a
/// query at once and reset the backoff, bypassing the 3600 s kiss-o'-death wait.
#[test]
fn kiss_o_death_wait_survives_a_network_flap_and_a_server_toggle() {
    let mut kod = reply(BUILD + 5, NONCE);
    kod[1] = 0;
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c.start_query(0, NONCE).unwrap();
    c.on_reply(100, &kod);
    let wait_end = 100 + 3_600_000;
    c.network_down();
    c.network_up(1_000);
    c.set_server_configured(2_000, false);
    c.set_server_configured(3_000, true);
    c.network_down();
    c.network_up(4_000);
    for now in (4_000..wait_end).step_by(10_000) {
        assert!(!c.query_due(now), "query due at {now} ms, inside the wait");
        assert!(c.start_query(now, NONCE).is_none());
    }
    assert!(!c.query_due(wait_end - 1));
    assert!(c.query_due(wait_end));
    assert!(c.start_query(wait_end, NONCE).is_some());
}

#[test]
fn no_query_is_started_when_none_is_due() {
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    assert!(c.query_due(0));
    c.start_query(0, NONCE).unwrap();
    assert!(!c.query_due(29_999));
    assert!(c.start_query(29_999, NONCE).is_none());
    assert!(c.query_due(30_000));
}

#[test]
fn a_kiss_o_death_with_a_wrong_nonce_cannot_delay_the_client() {
    let mut r = reply(BUILD + 5, [9; 8]);
    r[1] = 0;
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c.start_query(0, NONCE).unwrap();
    c.on_reply(100, &r);
    assert_eq!(c.next_deadline_ms(), Some(30_000));
}

#[test]
fn scenario_unsynchronised_server() {
    let mut r = reply(BUILD + 5, NONCE);
    r[0] |= 3 << 6;
    assert_eq!(
        parse_reply(&r, NONCE, 0, 10, BUILD),
        Err(Refusal::Unsynchronised)
    );
}

#[test]
fn other_refusals() {
    let ok = reply(BUILD + 5, NONCE);
    assert_eq!(
        parse_reply(&ok[..47], NONCE, 0, 10, BUILD),
        Err(Refusal::TooShort)
    );
    let mut r = ok;
    r[0] = (4 << 3) | 3; // client mode
    assert_eq!(
        parse_reply(&r, NONCE, 0, 10, BUILD),
        Err(Refusal::NotServerMode)
    );
    let mut r = ok;
    r[1] = 16;
    assert_eq!(
        parse_reply(&r, NONCE, 0, 10, BUILD),
        Err(Refusal::BadStratum)
    );
    let mut r = ok;
    r[40..48].fill(0);
    assert_eq!(
        parse_reply(&r, NONCE, 0, 10, BUILD),
        Err(Refusal::ZeroTransmit)
    );
    assert_eq!(parse_reply(&ok, NONCE, 0, 5_000, BUILD).map(|_| ()), Ok(()));
    assert_eq!(
        parse_reply(&ok, NONCE, 0, 5_001, BUILD),
        Err(Refusal::RoundTrip)
    );
    assert_eq!(
        parse_reply(&ok, NONCE, 10, 5, BUILD),
        Err(Refusal::RoundTrip)
    );
    // A longer datagram (extension fields) is fine.
    let mut long = ok.to_vec();
    long.extend([0u8; 20]);
    assert!(parse_reply(&long, NONCE, 0, 10, BUILD).is_ok());
}

#[test]
fn golden_datagram_from_a_public_server() {
    // Captured from pool.ntp.org on 2026-12-08 with this nonce; transmit time 1796759108 s.
    let nonce = [0x25, 0x0f, 0xd8, 0x1b, 0x43, 0x9a, 0xeb, 0x51];
    let d = common::golden("ntp_reply_pool.bin");
    assert_eq!(d.len(), 48);
    let s = parse_reply(&d, nonce, 1_000, 1_030, BUILD).unwrap();
    assert_eq!(s.unix_s(), 1_796_759_108);
    assert_eq!(
        parse_reply(&d, NONCE, 1_000, 1_030, BUILD),
        Err(Refusal::NonceMismatch)
    );
}

#[test]
fn scenario_time_in_1970() {
    let r = reply(0, NONCE);
    assert_eq!(
        parse_reply(&r, NONCE, 0, 10, BUILD),
        Err(Refusal::Implausible)
    );
    assert_eq!(
        parse_reply(&reply(BUILD - 1, NONCE), NONCE, 0, 10, BUILD),
        Err(Refusal::Implausible)
    );
    assert_eq!(
        parse_reply(&reply(BUILD + 631_152_001, NONCE), NONCE, 0, 10, BUILD),
        Err(Refusal::Implausible)
    );
    assert!(parse_reply(&reply(BUILD + 631_152_000, NONCE), NONCE, 0, 10, BUILD).is_ok());
    // A build time below the 2026 floor is raised to it.
    assert_eq!(
        parse_reply(&reply(BUILD - 1, NONCE), NONCE, 0, 10, 0),
        Err(Refusal::Implausible)
    );
    // Counted by the client.
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c.start_query(0, NONCE).unwrap();
    assert_eq!(
        c.on_reply(10, &r),
        ReplyOutcome::Refused(Refusal::Implausible)
    );
    assert_eq!(c.implausible_count(), 1);
    assert_eq!(c.status(10), ClockStatus::Unset);
}

#[test]
fn scenario_after_the_2036_rollover() {
    // NTP seconds for 2036-03-01T00:00:00Z in era 1.
    let mut r = reply(0, NONCE);
    r[40..44].copy_from_slice(&1_963_904u32.to_be_bytes());
    let s = parse_reply(&r, NONCE, 0, 10, BUILD).unwrap();
    assert_eq!(s.unix_s(), 2_087_942_400);
    // A build time after the rollover (era 1) also decodes.
    let build_2040 = 2_208_988_800u64;
    let s = parse_reply(&reply(build_2040 + 10, NONCE), NONCE, 0, 10, build_2040).unwrap();
    assert_eq!(s.unix_s(), build_2040 + 10);
}

#[test]
fn scenario_server_unreachable() {
    let mut c = SntpClient::new(BUILD);
    assert_eq!(c.next_deadline_ms(), None);
    c.set_server_configured(0, true);
    c.network_up(0);
    let mut sent = Vec::new();
    let mut now = 0;
    while sent.len() < 8 {
        if c.start_query(now, NONCE).is_some() {
            sent.push(now / 1000);
        }
        now = c.next_deadline_ms().unwrap();
    }
    assert_eq!(sent, [0, 30, 90, 210, 450, 750, 1050, 1350]);
    assert_eq!(c.status(now), ClockStatus::Unset);
}

#[test]
fn empty_server_disables_queries() {
    let mut c = SntpClient::new(BUILD);
    c.network_up(0);
    assert_eq!(c.next_deadline_ms(), None);
    assert!(c.start_query(0, NONCE).is_none());
    c.set_server_configured(5, true);
    assert!(c.start_query(5, NONCE).is_some());
    c.set_server_configured(6, false);
    assert!(c.start_query(10_000_000, NONCE).is_none());
    c.set_server_configured(7, true);
    c.network_down();
    assert!(c.start_query(10_000_000, NONCE).is_none());
}

#[test]
fn scenario_first_valid_reply() {
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    assert_eq!(c.status(0), ClockStatus::Unset);
    c.start_query(0, NONCE).unwrap();
    let out = c.on_reply(40, &reply(BUILD + 100, NONCE));
    assert_eq!(
        out,
        ReplyOutcome::Accepted {
            unix_s: BUILD + 100,
            jump_s: None
        }
    );
    assert_eq!(c.status(40), ClockStatus::Synced { last_sync_age_s: 0 });
    assert_eq!(
        c.status(40 + 61_000),
        ClockStatus::Synced {
            last_sync_age_s: 61
        }
    );
    // Refresh in 3600 s, retry schedule restarts at 30 s.
    assert_eq!(c.next_deadline_ms(), Some(40 + 3_600_000));
    // A duplicate of the accepted reply is not accepted again.
    assert_eq!(
        c.on_reply(50, &reply(BUILD + 100, NONCE)),
        ReplyOutcome::Refused(Refusal::Unsolicited)
    );
}

#[test]
fn failed_refresh_retries_with_the_short_backoff() {
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c.start_query(0, NONCE).unwrap();
    c.on_reply(10, &reply(BUILD, NONCE));
    let t = 10 + 3_600_000;
    assert!(c.start_query(t, NONCE).is_some());
    assert_eq!(c.next_deadline_ms(), Some(t + 30_000));
    assert!(matches!(c.status(t), ClockStatus::Synced { .. }));
}

/// Clock side of "Clock steps forward during a temporary limit": the client reports the
/// step; the charger keeps the monotonic end of the limit (charge-control D7).
#[test]
fn scenario_clock_steps_forward_clock_side() {
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c.start_query(0, NONCE).unwrap();
    c.on_reply(0, &reply(BUILD, NONCE));
    assert!(!c.jump_warning());
    // 3600 s later the server says +1800 s more than the running clock expects.
    let now = 3_600_000;
    c.start_query(now, NONCE).unwrap();
    let out = c.on_reply(now, &reply(BUILD + 3_600 + 1_800, NONCE));
    assert_eq!(
        out,
        ReplyOutcome::Accepted {
            unix_s: BUILD + 5_400,
            jump_s: Some(1_800)
        }
    );
    assert!(c.jump_warning());
    assert_eq!(c.jump_count(), 1);
    // A small step does not raise it, and clears the warning.
    let now2 = now + 3_600_000;
    c.start_query(now2, NONCE).unwrap();
    let out = c.on_reply(now2, &reply(BUILD + 5_400 + 3_600 + 59, NONCE));
    assert!(matches!(out, ReplyOutcome::Accepted { jump_s: None, .. }));
    assert!(!c.jump_warning());
    assert_eq!(c.jump_count(), 1);
}

#[test]
fn a_backward_step_is_reported_too() {
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    c.start_query(0, NONCE).unwrap();
    c.on_reply(0, &reply(BUILD + 1_000, NONCE));
    c.start_query(3_600_000, NONCE).unwrap();
    let out = c.on_reply(3_600_000, &reply(BUILD + 1_000, NONCE));
    assert_eq!(
        out,
        ReplyOutcome::Accepted {
            unix_s: BUILD + 1_000,
            jump_s: Some(-3_600)
        }
    );
}

/// The accessor of core 0 for the time left of a temporary limit (`m3-mqtt-discovery` D11).
#[test]
fn unix_time_runs_on_from_the_last_accepted_sample() {
    let mut c = SntpClient::new(BUILD);
    c.set_server_configured(0, true);
    c.network_up(0);
    assert_eq!(c.unix_s(1_000), None);
    c.start_query(1_000, NONCE).unwrap();
    c.on_reply(1_000, &reply(BUILD + 100, NONCE));
    assert_eq!(c.unix_s(1_000), Some(BUILD + 100));
    assert_eq!(c.unix_s(61_999), Some(BUILD + 160));
}
