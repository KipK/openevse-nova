//! Wall clock from SNTP (spec `wall-clock`, design D9): the request/reply codec, era and
//! plausibility handling, and a sans-IO query schedule. The firmware owns the UDP socket
//! and the random nonce; this module owns every decision.

use crate::validate::BUILD_FLOOR_UNIX_S;

pub const REQUEST_LEN: usize = 48;
/// A reply is accepted only within this round trip.
pub const MAX_ROUND_TRIP_MS: u64 = 5_000;
/// A sample is plausible up to this long after the firmware build time (20 years).
pub const PLAUSIBLE_WINDOW_S: u64 = 631_152_000;
/// Steps above this raise the "clock jump" warning.
pub const CLOCK_JUMP_S: u64 = 60;

pub const FIRST_RETRY_MS: u64 = 30_000;
pub const MAX_RETRY_MS: u64 = 300_000;
pub const REFRESH_MS: u64 = 3_600_000;
pub const KISS_WAIT_MS: u64 = 3_600_000;

const NTP_TO_UNIX_S: u64 = 2_208_988_800;
const MODE_SERVER: u8 = 4;

/// Version 4, mode 3 (client); the transmit timestamp is the nonce (RFC 4330 §6), which
/// the server must echo as originate timestamp.
pub fn sntp_request(nonce: [u8; 8]) -> [u8; REQUEST_LEN] {
    let mut req = [0u8; REQUEST_LEN];
    req[0] = (4 << 3) | 3;
    req[40..48].copy_from_slice(&nonce);
    req
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    TooShort,
    NotServerMode,
    /// The originate timestamp is not our nonce: spoofed, stale or for another client.
    NonceMismatch,
    /// Leap indicator 3.
    Unsynchronised,
    /// Stratum 0: the server asks clients to back off.
    KissODeath,
    /// Stratum 16 and above.
    BadStratum,
    ZeroTransmit,
    RoundTrip,
    /// Before the firmware build time or more than 20 years after it.
    Implausible,
    /// No request is outstanding (client only).
    Unsolicited,
}

/// An accepted time sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// Unix time in milliseconds at the moment the reply was received.
    pub unix_ms: u64,
}

impl Sample {
    pub fn unix_s(&self) -> u64 {
        self.unix_ms / 1000
    }
}

/// Total over arbitrary bytes. Check order matters: the nonce is verified before any
/// field a forger could use to delay the client (kiss-o'-death, stratum).
///
/// `build_unix_s` is the firmware build time; values below 2026-01-01 are raised to it.
pub fn parse_reply(
    buf: &[u8],
    nonce: [u8; 8],
    sent_ms: u64,
    recv_ms: u64,
    build_unix_s: u64,
) -> Result<Sample, Refusal> {
    if buf.len() < REQUEST_LEN {
        return Err(Refusal::TooShort);
    }
    if buf[0] & 7 != MODE_SERVER {
        return Err(Refusal::NotServerMode);
    }
    if buf[24..32] != nonce {
        return Err(Refusal::NonceMismatch);
    }
    // Stratum 0 first: ntpd and chrony send "RATE"/"DENY" with leap indicator 3.
    match buf[1] {
        0 => return Err(Refusal::KissODeath),
        1..=15 => {}
        _ => return Err(Refusal::BadStratum),
    }
    if buf[0] >> 6 == 3 {
        return Err(Refusal::Unsynchronised);
    }
    let secs = u32::from_be_bytes([buf[40], buf[41], buf[42], buf[43]]);
    let frac = u32::from_be_bytes([buf[44], buf[45], buf[46], buf[47]]);
    if secs == 0 && frac == 0 {
        return Err(Refusal::ZeroTransmit);
    }
    let rtt_ms = recv_ms
        .checked_sub(sent_ms)
        .filter(|rtt| *rtt <= MAX_ROUND_TRIP_MS)
        .ok_or(Refusal::RoundTrip)?;

    let build = build_unix_s.max(BUILD_FLOOR_UNIX_S);
    let unix_s = unix_from_ntp(secs, build).ok_or(Refusal::Implausible)?;
    if unix_s < build || unix_s - build > PLAUSIBLE_WINDOW_S {
        return Err(Refusal::Implausible);
    }
    let frac_ms = (u64::from(frac) * 1000) >> 32;
    Ok(Sample {
        unix_ms: unix_s * 1000 + frac_ms + rtt_ms / 2,
    })
}

/// NTP seconds are modulo 2^32. Pick the era that puts the time at or after the build
/// time, so the code stays correct past 2036-02-07.
fn unix_from_ntp(secs: u32, build_unix_s: u64) -> Option<u64> {
    let build_ntp = build_unix_s.checked_add(NTP_TO_UNIX_S)?;
    let mut ntp = ((build_ntp >> 32) << 32) | u64::from(secs);
    if ntp < build_ntp {
        ntp = ntp.checked_add(1 << 32)?;
    }
    // The result is a few thousand seconds past 2^32 at most, far below u64::MAX / 1000.
    ntp.checked_sub(NTP_TO_UNIX_S).filter(|u| *u < (1 << 50))
}

/// Clock status for clients.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockStatus {
    Unset,
    Synced { last_sync_age_s: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyOutcome {
    /// Feed `unix_s` to the charger's `set_wall_clock`. `jump_s` is the step against the
    /// running clock when it exceeded 60 s.
    Accepted {
        unix_s: u64,
        jump_s: Option<i64>,
    },
    Refused(Refusal),
}

/// Sans-IO SNTP schedule. One request is outstanding at a time. When
/// [`SntpClient::query_due`] holds, the runtime draws a fresh nonce, sends what
/// [`SntpClient::start_query`] returns and feeds datagrams to [`SntpClient::on_reply`].
#[derive(Debug)]
pub struct SntpClient {
    build_unix_s: u64,
    server_set: bool,
    net_up: bool,
    next_query_ms: Option<u64>,
    /// No query before this time: set by a kiss-o'-death and kept across network and
    /// server changes, so a Wi-Fi flap cannot shorten the wait (spec "Kiss-o'-death").
    kiss_until_ms: u64,
    backoff_ms: u64,
    pending: Option<([u8; 8], u64)>,
    /// (monotonic ms, unix ms) of the last accepted sample.
    anchor: Option<(u64, u64)>,
    jump_warning: bool,
    implausible: u32,
    ignored: u32,
    jumps: u32,
}

impl SntpClient {
    pub fn new(build_unix_s: u64) -> SntpClient {
        SntpClient {
            build_unix_s,
            server_set: false,
            net_up: false,
            next_query_ms: None,
            kiss_until_ms: 0,
            backoff_ms: FIRST_RETRY_MS,
            pending: None,
            anchor: None,
            jump_warning: false,
            implausible: 0,
            ignored: 0,
            jumps: 0,
        }
    }

    /// An empty server setting disables queries (spec "SNTP retry and refresh schedule").
    pub fn set_server_configured(&mut self, now_ms: u64, configured: bool) {
        if configured == self.server_set {
            return;
        }
        self.server_set = configured;
        self.reschedule(now_ms);
    }

    pub fn network_up(&mut self, now_ms: u64) {
        if !self.net_up {
            self.net_up = true;
            self.reschedule(now_ms);
        }
    }

    pub fn network_down(&mut self) {
        self.net_up = false;
        self.next_query_ms = None;
        self.pending = None;
    }

    fn reschedule(&mut self, now_ms: u64) {
        self.pending = None;
        self.backoff_ms = FIRST_RETRY_MS;
        self.next_query_ms =
            (self.server_set && self.net_up).then_some(now_ms.max(self.kiss_until_ms));
    }

    /// Whether a query is due: check before drawing a nonce.
    pub fn query_due(&self, now_ms: u64) -> bool {
        self.next_query_ms.is_some_and(|t| t <= now_ms)
    }

    /// The request to send now, or `None` if no query is due. `nonce` must be fresh
    /// random bytes.
    pub fn start_query(&mut self, now_ms: u64, nonce: [u8; 8]) -> Option<[u8; REQUEST_LEN]> {
        if !self.query_due(now_ms) {
            return None;
        }
        self.pending = Some((nonce, now_ms));
        self.next_query_ms = Some(now_ms.saturating_add(self.backoff_ms));
        self.backoff_ms = (self.backoff_ms * 2).min(MAX_RETRY_MS);
        Some(sntp_request(nonce))
    }

    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.next_query_ms
    }

    pub fn on_reply(&mut self, now_ms: u64, datagram: &[u8]) -> ReplyOutcome {
        let Some((nonce, sent_ms)) = self.pending else {
            self.ignored = self.ignored.saturating_add(1);
            return ReplyOutcome::Refused(Refusal::Unsolicited);
        };
        match parse_reply(datagram, nonce, sent_ms, now_ms, self.build_unix_s) {
            Ok(sample) => self.accept(now_ms, sample),
            Err(r) => {
                self.ignored = self.ignored.saturating_add(1);
                match r {
                    Refusal::Implausible => self.implausible = self.implausible.saturating_add(1),
                    Refusal::KissODeath => {
                        self.pending = None;
                        self.kiss_until_ms = now_ms.saturating_add(KISS_WAIT_MS);
                        self.next_query_ms = Some(
                            self.next_query_ms
                                .map_or(self.kiss_until_ms, |n| n.max(self.kiss_until_ms)),
                        );
                    }
                    _ => {}
                }
                ReplyOutcome::Refused(r)
            }
        }
    }

    fn accept(&mut self, now_ms: u64, sample: Sample) -> ReplyOutcome {
        let jump_s = self.anchor.and_then(|(at_ms, unix_ms)| {
            let expected = i128::from(unix_ms) + i128::from(now_ms.saturating_sub(at_ms));
            let step_ms = i128::from(sample.unix_ms) - expected;
            let step_s = i64::try_from(step_ms / 1000).unwrap_or(i64::MAX);
            (step_s.unsigned_abs() > CLOCK_JUMP_S).then_some(step_s)
        });
        self.jump_warning = jump_s.is_some();
        if jump_s.is_some() {
            self.jumps = self.jumps.saturating_add(1);
        }
        self.anchor = Some((now_ms, sample.unix_ms));
        self.pending = None;
        self.backoff_ms = FIRST_RETRY_MS;
        self.next_query_ms = Some(now_ms.saturating_add(REFRESH_MS));
        ReplyOutcome::Accepted {
            unix_s: sample.unix_s(),
            jump_s,
        }
    }

    pub fn status(&self, now_ms: u64) -> ClockStatus {
        match self.anchor {
            None => ClockStatus::Unset,
            Some((at_ms, _)) => ClockStatus::Synced {
                last_sync_age_s: u32::try_from(now_ms.saturating_sub(at_ms) / 1000)
                    .unwrap_or(u32::MAX),
            },
        }
    }

    /// The Unix time now, run on from the last accepted sample; `None` without one.
    pub fn unix_s(&self, now_ms: u64) -> Option<u64> {
        self.anchor
            .map(|(at_ms, unix_ms)| unix_ms.saturating_add(now_ms.saturating_sub(at_ms)) / 1000)
    }

    /// The "clock jump" warning: the latest accepted sample stepped the clock by more
    /// than 60 s. Cleared by the next sample that does not.
    pub fn jump_warning(&self) -> bool {
        self.jump_warning
    }
    pub fn jump_count(&self) -> u32 {
        self.jumps
    }
    pub fn implausible_count(&self) -> u32 {
        self.implausible
    }
    /// Refused replies of any kind.
    pub fn ignored_count(&self) -> u32 {
        self.ignored
    }
}
