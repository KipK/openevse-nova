//! Reconnection policy (design D3): bounded backoff, the upload yield, and the error kinds.
//!
//! The task reports what happened (`connected`, `failed`, `settings_changed`, `yield_to_upload`,
//! `resume`) and asks when it may attempt next. It reads no clock and no RNG: `now_ms` is the
//! monotonic Embassy time and the jitter comes from the firmware RNG.

/// First retry delay, and the one a settings change or a resume starts from.
pub const BACKOFF_MIN_MS: u32 = 2_000;
/// Cap of the doubling, and the wait after a refused CONNECT.
pub const BACKOFF_MAX_MS: u32 = 60_000;
/// The wait after a refused certificate, or a date that could not be checked (`m6-mqtt-tls` D6):
/// only those attempts compute signatures.
pub const TLS_RETRY_MS: u32 = 60_000;
/// A session that stayed up this long resets the backoff.
pub const STABLE_SESSION_MS: u64 = 60_000;
/// What an encrypted attempt leaves in the memory that a reset keeps, while it is under way.
pub const ATTEMPT_MARK: u32 = 0x4d51_5454;
/// The wait after a reset during an encrypted attempt: time to log in and change the settings, or to
/// update, should the broker be what resets Nova (`m6-mqtt-tls` D6).
pub const RESET_HOLD_MS: u64 = 300_000;
/// Largest jitter, in thousandths of the delay (±20 %).
pub const JITTER_MAX_PERMILLE: i32 = 200;

/// The last error of the MQTT status (D3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Dns,
    Tcp,
    Timeout,
    /// CONNACK reason 0x86 (bad credentials) or 0x87 (not authorized).
    RefusedAuth,
    /// Any other refusal in the CONNACK.
    Refused,
    /// A packet that does not decode, such as the CONNACK of a 3.1.1-only broker under MQTT 5.
    Protocol,
    NoMemory,
    /// The broker's certificate is refused, or the stored one is damaged.
    TlsCertificate,
    /// Any other failure of the encrypted handshake, a connection cut during it included.
    TlsHandshake,
    /// The dates of a certificate cannot be checked yet.
    ClockNotSet,
}

/// Whether no connection may be opened yet: an encrypted one waits for the image mark, so that a
/// broker that makes Nova reset cannot bring the former version back (`m6-mqtt-tls` D6). A restart
/// that is requested is [`Reconnect::stop`].
pub fn held_for_image_mark(tls: bool, image_confirmed: bool) -> bool {
    tls && !image_confirmed
}

impl ErrorKind {
    /// A refused CONNECT waits the full cap before the next attempt.
    pub fn is_refusal(self) -> bool {
        matches!(self, ErrorKind::RefusedAuth | ErrorKind::Refused)
    }
}

/// Maps a CONNACK reason code to an error, `None` for success (0x00). `minimq` turns the MQTT
/// 3.1.1 return codes 4 and 5 into 0x86 and 0x87 (A19), so one table serves both protocols. A
/// CONNACK that does not decode is [`ErrorKind::Protocol`], decided by the caller.
pub fn connack_error(reason: u8) -> Option<ErrorKind> {
    match reason {
        0x00 => None,
        0x86 | 0x87 => Some(ErrorKind::RefusedAuth),
        _ => Some(ErrorKind::Refused),
    }
}

/// When the next attempt may start. One per MQTT task; plain data, no lock.
#[derive(Clone, Copy, Debug)]
pub struct Reconnect {
    /// Base of the next delay, before jitter.
    next_delay_ms: u32,
    /// Earliest start of the next attempt, monotonic ms.
    not_before_ms: u64,
    /// When the current session was established, if one is up.
    up_since_ms: Option<u64>,
    /// An upload holds the memory: no attempt until [`Reconnect::resume`] (D5, I9, I10).
    yielded: bool,
    /// A factory reset began or a restart is requested: no attempt any more, whatever else is
    /// reported (D7).
    stopped: bool,
    /// The wait is for the clock.
    awaits_clock: bool,
    /// A set clock already shortened a wait: not again before a success or new settings, so that
    /// a verifier that still says [`ErrorKind::ClockNotSet`] is not retried at each turn.
    clock_tried: bool,
    /// No attempt before this, whatever else shortens the wait, but for new settings.
    held_until_ms: u64,
}

impl Default for Reconnect {
    fn default() -> Self {
        Self::new()
    }
}

impl Reconnect {
    /// Ready to attempt at once.
    pub const fn new() -> Self {
        Reconnect {
            next_delay_ms: BACKOFF_MIN_MS,
            not_before_ms: 0,
            up_since_ms: None,
            yielded: false,
            stopped: false,
            awaits_clock: false,
            clock_tried: false,
            held_until_ms: 0,
        }
    }

    /// At the start of the firmware, `word` being what the last run left where [`ATTEMPT_MARK`] goes:
    /// with the mark, that run ended by a reset during an encrypted attempt.
    pub fn at_start(word: u32, now_ms: u64) -> Self {
        let held = if word == ATTEMPT_MARK {
            RESET_HOLD_MS
        } else {
            0
        };
        Reconnect {
            held_until_ms: now_ms.saturating_add(held),
            ..Self::new()
        }
    }

    /// Whether the last run ended by a reset during an encrypted attempt, and attempts wait for it.
    pub fn is_held(&self, now_ms: u64) -> bool {
        now_ms < self.held_until_ms
    }

    /// Earliest start of the next attempt; `None` while yielded or stopped, whatever the backoff
    /// says.
    pub fn next_attempt_at(&self) -> Option<u64> {
        (!self.yielded && !self.stopped).then_some(self.not_before_ms.max(self.held_until_ms))
    }

    /// A factory reset began, or a restart is requested: no attempt follows, ever (D7, task 5.4;
    /// `m6-mqtt-tls` D6). Nothing reported afterwards revives it.
    pub fn stop(&mut self) {
        self.stopped = true;
        self.up_since_ms = None;
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// The wall clock is set. To be told at each turn while it is, at least every 5 s, and not
    /// only when it gets set: it may be set while the attempt that misses it is still running.
    pub fn clock_is_set(&mut self, now_ms: u64) {
        if core::mem::take(&mut self.awaits_clock)
            && !core::mem::replace(&mut self.clock_tried, true)
        {
            self.not_before_ms = self.not_before_ms.min(now_ms);
        }
    }

    pub fn may_attempt(&self, now_ms: u64) -> bool {
        self.next_attempt_at().is_some_and(|at| now_ms >= at)
    }

    pub fn is_yielded(&self) -> bool {
        self.yielded
    }

    /// CONNACK accepted: the session is up from `now_ms`.
    pub fn connected(&mut self, now_ms: u64) {
        self.up_since_ms = Some(now_ms);
        self.clock_tried = false;
    }

    /// An attempt failed or the session was lost at `now_ms`. `jitter_permille` is a random
    /// value from the firmware RNG, clamped to ±20 %; a refusal ignores it (it waits the full
    /// 60 s, never less).
    pub fn failed(&mut self, now_ms: u64, kind: ErrorKind, jitter_permille: i32) {
        let was_stable = self
            .up_since_ms
            .take()
            .is_some_and(|up| now_ms.saturating_sub(up) >= STABLE_SESSION_MS);
        if was_stable {
            self.next_delay_ms = BACKOFF_MIN_MS;
        }
        self.awaits_clock = kind == ErrorKind::ClockNotSet;
        let delay_ms = if kind.is_refusal() {
            self.next_delay_ms = BACKOFF_MAX_MS;
            BACKOFF_MAX_MS
        } else if matches!(kind, ErrorKind::TlsCertificate | ErrorKind::ClockNotSet) {
            TLS_RETRY_MS
        } else {
            let base = self.next_delay_ms;
            self.next_delay_ms = base.saturating_mul(2).min(BACKOFF_MAX_MS);
            jittered(base, jitter_permille)
        };
        self.not_before_ms = now_ms.saturating_add(u64::from(delay_ms));
    }

    /// New settings were stored: attempt at once with the stored values, backoff reset. While
    /// yielded it records the change; `yielded` still holds every attempt until
    /// [`Reconnect::resume`].
    pub fn settings_changed(&mut self, now_ms: u64) {
        self.up_since_ms = None;
        self.clock_tried = false;
        self.held_until_ms = 0;
        self.restart(now_ms);
    }

    /// An upload took the memory: the session is gone and no attempt follows (I9).
    pub fn yield_to_upload(&mut self) {
        self.yielded = true;
        self.up_since_ms = None;
    }

    /// The upload's memory is freed and it did not end in a restart: attempt at once, without
    /// the backoff (I10).
    /// A no-op unless yielded: an upload that never yielded (refused before its PIN, or a second
    /// one, I11) must not cut a running backoff or the 60 s wait after a refusal.
    pub fn resume(&mut self, now_ms: u64) {
        if !self.yielded || self.stopped {
            return;
        }
        self.yielded = false;
        self.restart(now_ms);
    }

    fn restart(&mut self, now_ms: u64) {
        self.next_delay_ms = BACKOFF_MIN_MS;
        self.not_before_ms = now_ms;
        self.awaits_clock = false;
    }
}

/// How long a connected session may take to close in order (`offline`, then DISCONNECT) once new
/// settings or a factory reset arrive, before it is cut (D3).
pub const SETTINGS_GRACE_MS: u64 = 1_000;

/// Whether a session that must close (new settings, a factory reset) is cut now. A connected one
/// gets [`SETTINGS_GRACE_MS`] to close in order. One that is not connected yet (DNS, TCP connect,
/// CONNECT, the `online` publish, the SUBSCRIBEs) has no DISCONNECT to send and is cut at once, so
/// nothing of it (a CONNECT, a retained `online`) goes out after the close began.
pub fn cut_closing_session(connected: bool, closing_for_ms: u64) -> bool {
    !connected || closing_for_ms >= SETTINGS_GRACE_MS
}

/// `base` moved by `permille` thousandths, clamped to ±20 % and to the 60 s cap, so that a
/// broker that returns is retried within 60 s.
fn jittered(base_ms: u32, permille: i32) -> u32 {
    let permille = permille.clamp(-JITTER_MAX_PERMILLE, JITTER_MAX_PERMILLE);
    let moved = i64::from(base_ms) * i64::from(1000 + permille) / 1000;
    moved.clamp(0, i64::from(BACKOFF_MAX_MS)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000;

    /// A failed attempt at `*now`, then the clock moves to the earliest next attempt.
    fn fail_and_wait(r: &mut Reconnect, now: &mut u64, kind: ErrorKind) -> u64 {
        let before = *now;
        r.failed(*now, kind, 0);
        *now = r.next_attempt_at().expect("not yielded");
        *now - before
    }

    #[test]
    fn scenario_broker_restarted() {
        let mut r = Reconnect::new();
        r.connected(0);
        // The broker stops at 10 s, answers again from 40 s; attempts fail until then.
        let (down_at, back_at) = (10 * S, 40 * S);
        let mut now = down_at;
        r.failed(now, ErrorKind::Tcp, 0);
        loop {
            now = r.next_attempt_at().expect("not yielded");
            if now >= back_at {
                break;
            }
            r.failed(now, ErrorKind::Tcp, 0);
        }
        assert!(
            now - back_at <= 60 * S,
            "reconnected {} ms after",
            now - back_at
        );
        r.connected(now);
    }

    #[test]
    fn backoff_doubles_to_the_cap_and_stays() {
        let mut r = Reconnect::new();
        let mut now = 0;
        let waits: std::vec::Vec<u64> = (0..8)
            .map(|_| fail_and_wait(&mut r, &mut now, ErrorKind::Timeout))
            .collect();
        assert_eq!(
            waits,
            [2 * S, 4 * S, 8 * S, 16 * S, 32 * S, 60 * S, 60 * S, 60 * S]
        );
    }

    #[test]
    fn jitter_is_clamped_to_twenty_percent_and_never_passes_the_cap() {
        let mut r = Reconnect::new();
        r.failed(0, ErrorKind::Tcp, 10_000);
        assert_eq!(r.next_attempt_at(), Some(2_400));
        r.failed(0, ErrorKind::Tcp, -10_000);
        assert_eq!(r.next_attempt_at(), Some(3_200)); // 4 s - 20 %
        let mut r = Reconnect::new();
        for _ in 0..8 {
            r.failed(0, ErrorKind::Tcp, 200);
        }
        assert_eq!(r.next_attempt_at(), Some(60_000));
    }

    #[test]
    fn a_session_up_for_60s_resets_the_backoff() {
        let mut r = Reconnect::new();
        let mut now = 0;
        for _ in 0..4 {
            fail_and_wait(&mut r, &mut now, ErrorKind::Tcp);
        }
        r.connected(now);
        now += 60 * S;
        r.failed(now, ErrorKind::Timeout, 0);
        assert_eq!(r.next_attempt_at(), Some(now + 2 * S));
    }

    #[test]
    fn a_shorter_session_keeps_the_backoff() {
        let mut r = Reconnect::new();
        let mut now = 0;
        for _ in 0..3 {
            fail_and_wait(&mut r, &mut now, ErrorKind::Tcp);
        }
        r.connected(now);
        now += 59 * S;
        r.failed(now, ErrorKind::Timeout, 0);
        assert_eq!(r.next_attempt_at(), Some(now + 16 * S));
    }

    #[test]
    fn scenario_wrong_password() {
        for kind in [ErrorKind::RefusedAuth, ErrorKind::Refused] {
            let mut r = Reconnect::new();
            // Even a downward jitter does not shorten the wait.
            r.failed(5 * S, kind, -200);
            assert_eq!(r.next_attempt_at(), Some(65 * S));
            assert!(!r.may_attempt(65 * S - 1));
            assert!(r.may_attempt(65 * S));
            // A refusal leaves the backoff at its cap for what follows.
            r.failed(65 * S, ErrorKind::Tcp, 0);
            assert_eq!(r.next_attempt_at(), Some(125 * S));
        }
    }

    #[test]
    fn scenario_upload_refused() {
        let mut r = Reconnect::new();
        let mut now = 0;
        for _ in 0..4 {
            fail_and_wait(&mut r, &mut now, ErrorKind::Tcp);
        }
        r.connected(now);
        now += 5 * S;
        r.yield_to_upload();
        assert!(r.is_yielded());
        // The upload is refused 1 s later: an attempt at once, backoff reset to 2 s.
        now += S;
        r.resume(now);
        assert!(r.may_attempt(now));
        r.failed(now, ErrorKind::Tcp, 0);
        assert_eq!(r.next_attempt_at(), Some(now + 2 * S));
    }

    #[test]
    fn resume_without_a_yield_changes_nothing() {
        let mut r = Reconnect::new();
        r.failed(5 * S, ErrorKind::Refused, 0);
        r.resume(6 * S);
        assert_eq!(r.next_attempt_at(), Some(65 * S));
        let mut r = Reconnect::new();
        r.failed(0, ErrorKind::Tcp, 0);
        r.failed(2 * S, ErrorKind::Tcp, 0);
        r.resume(3 * S);
        assert_eq!(r.next_attempt_at(), Some(6 * S));
        r.failed(6 * S, ErrorKind::Tcp, 0);
        assert_eq!(r.next_attempt_at(), Some(14 * S)); // the doubling went on: 8 s
    }

    #[test]
    fn scenario_upload_abandoned() {
        let mut r = Reconnect::new();
        r.connected(0);
        r.yield_to_upload();
        // Neither time nor a failure report starts an attempt while the memory is held.
        for now in [0, 2 * S, 1_000 * S] {
            assert!(!r.may_attempt(now));
        }
        r.failed(10 * S, ErrorKind::Tcp, 0);
        assert_eq!(r.next_attempt_at(), None);
        r.settings_changed(11 * S);
        assert_eq!(r.next_attempt_at(), None);
        // The memory is freed at 20 s: an attempt starts at once, not after the backoff.
        r.resume(20 * S);
        assert_eq!(r.next_attempt_at(), Some(20 * S));
        assert!(r.may_attempt(20 * S));
    }

    #[test]
    fn no_attempt_follows_a_factory_reset() {
        let mut r = Reconnect::new();
        r.connected(0);
        r.stop();
        assert!(r.is_stopped());
        // Neither the clock, a failure report, a settings change, an upload that yields and
        // resumes, nor a connection report starts an attempt: only the restart does.
        let mut now = 0;
        for step in 0..4 {
            assert!(!r.may_attempt(now), "step {step}");
            assert_eq!(r.next_attempt_at(), None);
            r.failed(now, ErrorKind::Tcp, 0);
            r.settings_changed(now);
            r.yield_to_upload();
            r.resume(now);
            r.connected(now);
            now += 1_000 * S;
        }
        assert!(!r.may_attempt(u64::MAX));
    }

    #[test]
    fn a_settings_change_attempts_at_once_with_the_backoff_reset() {
        let mut r = Reconnect::new();
        let mut now = 0;
        for _ in 0..5 {
            fail_and_wait(&mut r, &mut now, ErrorKind::Tcp);
        }
        r.settings_changed(now + S);
        assert!(r.may_attempt(now + S));
        r.failed(now + S, ErrorKind::Dns, 0);
        assert_eq!(r.next_attempt_at(), Some(now + S + 2 * S));
    }

    #[test]
    fn scenario_broker_that_resets_nova() {
        // Nothing left, or what an image that did not know the word left there.
        for word in [0, 1, u32::MAX, !ATTEMPT_MARK] {
            let r = Reconnect::at_start(word, 3 * S);
            assert!(r.may_attempt(3 * S) && !r.is_held(3 * S), "{word:#x}");
        }
        let end = 3 * S + RESET_HOLD_MS;
        let started = Reconnect::at_start(ATTEMPT_MARK, 3 * S);
        let held = |r: &Reconnect| r.next_attempt_at() == Some(end) && !r.may_attempt(end - 1);
        assert!(held(&started) && started.may_attempt(end));
        assert!(started.is_held(end - 1) && !started.is_held(end));
        // Neither the clock nor an update or a language given up shortens it.
        let mut r = started;
        r.clock_is_set(4 * S);
        r.yield_to_upload();
        r.resume(5 * S);
        assert!(held(&r));
        // New settings do: the broker may be another one.
        r.settings_changed(6 * S);
        assert!(r.may_attempt(6 * S));
        // And a restart or a factory reset allows none at all.
        let mut r = started;
        r.stop();
        assert!(!r.may_attempt(end));
    }

    // The table of `m6-mqtt-tls` D6. Its two lines "no connection" (the image mark, a requested
    // restart) are decided by the firmware's use of `held_for_image_mark` and `stop`: L2.

    #[test]
    fn scenario_wrong_certificate_for_a_day() {
        let mut r = Reconnect::new();
        let (mut now, mut attempts) = (0, 0);
        while now < 86_400 * S {
            // No jitter shortens it, and a set clock does not.
            r.failed(now, ErrorKind::TlsCertificate, -200);
            r.clock_is_set(now);
            let next = r.next_attempt_at().expect("not stopped");
            assert_eq!(next - now, 60 * S);
            (now, attempts) = (next, attempts + 1);
        }
        assert_eq!(attempts, 1440);
    }

    #[test]
    fn scenario_clock_set_after_the_start() {
        let mut r = Reconnect::new();
        r.failed(0, ErrorKind::ClockNotSet, 0);
        assert_eq!(r.next_attempt_at(), Some(60 * S));
        r.clock_is_set(40 * S);
        assert_eq!(r.next_attempt_at(), Some(40 * S));
        // Told again later, it does not move the attempt.
        r.clock_is_set(45 * S);
        assert_eq!(r.next_attempt_at(), Some(40 * S));
    }

    /// The clock is set between the attempt that missed it and its report.
    #[test]
    fn a_clock_set_during_the_attempt_is_not_missed() {
        let mut r = Reconnect::new();
        r.clock_is_set(9 * S);
        r.failed(10 * S, ErrorKind::ClockNotSet, 0);
        r.clock_is_set(11 * S);
        assert_eq!(r.next_attempt_at(), Some(11 * S));
    }

    /// A verifier that keeps saying so after the clock was told as set is not retried at each turn.
    #[test]
    fn a_set_clock_shortens_one_wait_only() {
        let mut r = Reconnect::new();
        r.failed(0, ErrorKind::ClockNotSet, 0);
        r.clock_is_set(S);
        assert_eq!(r.next_attempt_at(), Some(S));
        for turn in 1..4 {
            let now = turn * 60 * S;
            r.failed(now, ErrorKind::ClockNotSet, 0);
            r.clock_is_set(now + S);
            assert_eq!(r.next_attempt_at(), Some(now + 60 * S), "turn {turn}");
        }
        // Until a success, or new settings.
        r.connected(300 * S);
        r.failed(400 * S, ErrorKind::ClockNotSet, 0);
        r.clock_is_set(401 * S);
        assert_eq!(r.next_attempt_at(), Some(401 * S));
        r.settings_changed(500 * S);
        r.failed(500 * S, ErrorKind::ClockNotSet, 0);
        r.clock_is_set(501 * S);
        assert_eq!(r.next_attempt_at(), Some(501 * S));
    }

    #[test]
    fn scenario_house_without_a_clock() {
        let mut r = Reconnect::new();
        r.failed(0, ErrorKind::TlsCertificate, 0);
        // The right certificate is back at once: within 75 s.
        assert!(r.may_attempt(75 * S));
        assert!(!r.may_attempt(59 * S));
    }

    #[test]
    fn scenario_broker_that_restarts_during_a_handshake() {
        let mut r = Reconnect::new();
        let mut now = 0;
        for _ in 0..5 {
            fail_and_wait(&mut r, &mut now, ErrorKind::TlsHandshake);
        }
        r.connected(now);
        // Ten minutes, then the session is lost and the next handshake is cut.
        now += 600 * S;
        assert_eq!(fail_and_wait(&mut r, &mut now, ErrorKind::Tcp), 2 * S);
        let back = now + 3 * S;
        assert_eq!(
            fail_and_wait(&mut r, &mut now, ErrorKind::TlsHandshake),
            4 * S
        );
        assert!(now - back <= 10 * S);
    }

    /// A refused certificate waits its minute and leaves the usual delays as they were.
    #[test]
    fn a_certificate_wait_does_not_raise_the_backoff() {
        let mut r = Reconnect::new();
        let mut now = 0;
        fail_and_wait(&mut r, &mut now, ErrorKind::TlsCertificate);
        assert_eq!(
            fail_and_wait(&mut r, &mut now, ErrorKind::TlsHandshake),
            2 * S
        );
        // A settings change, a certificate included, attempts at once.
        r.failed(now, ErrorKind::ClockNotSet, 0);
        r.settings_changed(now + S);
        assert!(r.may_attempt(now + S));
        r.clock_is_set(now + 2 * S);
        assert_eq!(r.next_attempt_at(), Some(now + S));
    }

    #[test]
    fn connack_reason_codes_map_to_error_kinds() {
        assert_eq!(connack_error(0x00), None);
        for code in [0x86, 0x87] {
            assert_eq!(
                connack_error(code),
                Some(ErrorKind::RefusedAuth),
                "{code:#x}"
            );
        }
        for code in [
            0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x88, 0x89, 0x8a, 0x95, 0x9f,
        ] {
            assert_eq!(connack_error(code), Some(ErrorKind::Refused), "{code:#x}");
        }
        // Every non-zero byte is an error, none is a success.
        assert!((1..=255u8).all(|c| connack_error(c).is_some()));
    }

    /// Safety review N1: a settings change or a factory reset during DNS, TCP connect, CONNECT or
    /// SUBSCRIBE cuts the attempt at once (nothing goes out after it), a connected session gets the
    /// grace to close in order.
    #[test]
    fn scenario_close_before_connected_is_cut_at_once() {
        assert!(cut_closing_session(false, 0));
        assert!(!cut_closing_session(true, 0));
        assert!(!cut_closing_session(true, SETTINGS_GRACE_MS - 1));
        assert!(cut_closing_session(true, SETTINGS_GRACE_MS));
        assert!(cut_closing_session(true, u64::MAX));
    }
}
