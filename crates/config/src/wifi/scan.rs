//! The Wi-Fi scan's decisions (change `m1-web-ui`, design D10, task 3.2), sans-IO like the link
//! policy beside it: the `wifi` task, which owns the radio, feeds time in and performs what these
//! types decide; the HTTP handler never waits on the radio.
//!
//! - [`ScanGate`] is the task's own state: what the radio is busy with, when it may be asked
//!   again, and whether a due station attempt must wait.
//! - [`ScanMailbox`] is the hand-off between a handler and the task: a depth-1 request slot, the
//!   published `idle` flag, numbered requests and the numbered result.
//!
//! Rules (spec `network` and `local-api`, design D10):
//! - a request is refused `busy` at once while a scan, a station attempt or a retry after a
//!   refused radio configuration runs, for [`SCAN_SPACING_MS`] after a scan that ended, and for
//!   [`SCAN_COOLDOWN_MS`] after one that timed out (no public call stops a dropped scan, so the
//!   radio is left alone for twice the bound);
//! - a scan is bounded at [`SCAN_BOUND_MS`] by its owner, which drops the future on timeout;
//! - an answer less than [`SCAN_MIN_MS`] after the start, empty or not, is a failure: an active
//!   scan cannot end that fast, and the leftover of a dropped scan answers `Ok` with no network
//!   at 0 ms (probe 0.3: 5-6 ms). A real scan is then probably still running in the driver, so it
//!   is treated like a timeout: the cool-down, not only the spacing;
//! - a request refused for want of heap starts the spacing too, so the handlers are answered
//!   `busy` at once and the task is not woken for each retry;
//! - one request is outstanding at a time ([`ScanMailbox::submit`] refuses while the previous
//!   one is not released): one handler waits for the answer, which is its own;
//! - a station attempt that falls due inside the cool-down waits for its end; the policy's own
//!   timers are not touched, and a scan never stores anything or changes the radio mode.

use heapless::Vec;

/// A scan not ended after this long is abandoned by its owner (the future is dropped).
pub const SCAN_BOUND_MS: u64 = 5_000;
/// A scan request is refused this long after a scan ended, so back-to-back scans cannot keep the
/// radio off-channel (F-I2).
pub const SCAN_SPACING_MS: u64 = 3_000;
/// A scan request, and a station attempt, wait this long after a scan timed out: twice the bound,
/// far above the 481 ms the dropped scan lasted at L2 (F19 (5)).
pub const SCAN_COOLDOWN_MS: u64 = 10_000;
/// A result sooner than this after the start is a failure, not an empty list.
pub const SCAN_MIN_MS: u64 = 100;
/// A handler answers `scan_failed` when the task has not replied after this long (the scan bound
/// plus 1 s).
pub const SCAN_REPLY_BOUND_MS: u64 = SCAN_BOUND_MS + 1_000;
/// The driver is asked for at most this many networks (`ScanConfig::with_max`).
pub const SCAN_DRIVER_MAX_ENTRIES: usize = 24;
/// The mailbox keeps at most this many entries, the filtered, deduplicated and strongest ones
/// (`api::wifi_scan::MAX_NETWORKS`, the reply's bound; the task selects them once).
pub const SCAN_MAX_ENTRIES: usize = 12;
/// An SSID is at most 32 bytes (IEEE 802.11).
pub const SSID_BYTES: usize = 32;

/// What the radio owner is busy with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Scanning,
    /// A station connection attempt (`attempt()`, at most 20 s) or its wait for the cool-down.
    Connecting,
    /// The wait after a refused radio configuration.
    RadioRetry,
    /// A Wi-Fi join runs (`m1-setup-network` D5): it owns the radio, scans are refused.
    Joining,
}

/// How a scan the gate admitted ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanEnd {
    /// The driver returned a list (possibly empty).
    Result,
    /// The driver reported an error.
    DriverError,
    /// [`SCAN_BOUND_MS`] passed and the future was dropped.
    TimedOut,
}

/// What a scan that ended is answered with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanVerdict {
    /// 200 with the list.
    Reply,
    /// 503 `scan_failed`.
    Failed,
}

/// The task's decision on a request it took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Scan now (the gate is `Scanning` from here).
    Run,
    /// Answer 503 `busy`, touch nothing.
    Busy,
}

/// Sans-IO scan gate, owned by the `wifi` task.
#[derive(Clone, Debug)]
pub struct ScanGate {
    activity: Activity,
    scan_started_ms: u64,
    /// No scan is admitted before this (spacing or cool-down, whichever ends later).
    refuse_until_ms: u64,
    /// No station attempt starts before this (only a timed-out scan sets it).
    cooldown_until_ms: u64,
}

impl Default for ScanGate {
    fn default() -> Self {
        Self::new()
    }
}

impl ScanGate {
    pub const fn new() -> Self {
        ScanGate {
            activity: Activity::Idle,
            scan_started_ms: 0,
            refuse_until_ms: 0,
            cooldown_until_ms: 0,
        }
    }

    pub fn activity(&self) -> Activity {
        self.activity
    }

    /// A scan request would be admitted now. This is what the task publishes (`idle`/`busy`) to
    /// the handlers: it changes with the activity and at [`ScanGate::next_deadline_ms`].
    pub fn is_idle(&self, now_ms: u64) -> bool {
        self.activity == Activity::Idle && now_ms >= self.refuse_until_ms
    }

    /// Decide on a request the task took from its slot.
    pub fn admit(&mut self, now_ms: u64) -> Admission {
        if !self.is_idle(now_ms) {
            return Admission::Busy;
        }
        self.activity = Activity::Scanning;
        self.scan_started_ms = now_ms;
        Admission::Run
    }

    /// The scan admitted by [`ScanGate::admit`] ended at `now_ms`. Any end starts the spacing; a
    /// timeout starts the cool-down instead (which also holds station attempts).
    pub fn scan_ended(&mut self, now_ms: u64, end: ScanEnd) -> ScanVerdict {
        if self.activity != Activity::Scanning {
            // The task never ends a scan it did not start; nothing to undo.
            return ScanVerdict::Failed;
        }
        self.activity = Activity::Idle;
        match end {
            ScanEnd::TimedOut => {
                self.start_cooldown(now_ms);
                ScanVerdict::Failed
            }
            ScanEnd::DriverError => {
                self.start_spacing(now_ms);
                ScanVerdict::Failed
            }
            ScanEnd::Result => {
                if now_ms.saturating_sub(self.scan_started_ms) < SCAN_MIN_MS {
                    // The leftover of a dropped scan: the real one is probably still running.
                    self.start_cooldown(now_ms);
                    ScanVerdict::Failed
                } else {
                    self.start_spacing(now_ms);
                    ScanVerdict::Reply
                }
            }
        }
    }

    /// The task refused a request for want of heap: handlers are answered `busy` at once for the
    /// spacing instead of waking the task each time.
    pub fn heap_refused(&mut self, now_ms: u64) {
        self.start_spacing(now_ms);
    }

    fn start_cooldown(&mut self, now_ms: u64) {
        self.cooldown_until_ms = now_ms.saturating_add(SCAN_COOLDOWN_MS);
        self.refuse_until_ms = self.refuse_until_ms.max(self.cooldown_until_ms);
    }

    fn start_spacing(&mut self, now_ms: u64) {
        self.refuse_until_ms = self
            .refuse_until_ms
            .max(now_ms.saturating_add(SCAN_SPACING_MS));
    }

    /// A station attempt that is due must not start before this (`None`: start it). A scan never
    /// runs beside it: the task is in one place at a time, so only the cool-down can hold it.
    pub fn connect_hold_until_ms(&self, now_ms: u64) -> Option<u64> {
        (now_ms < self.cooldown_until_ms).then_some(self.cooldown_until_ms)
    }

    /// The task starts a station attempt (or its wait for the cool-down). It must not run during
    /// a join: group 3 starts no policy attempt and no access-point fallback while the task is
    /// inside the join. A call then is a bug (debug assertion) and never overwrites `Joining`.
    pub fn connect_started(&mut self) {
        debug_assert_ne!(self.activity, Activity::Joining, "attempt during a join");
        if self.activity != Activity::Joining {
            self.activity = Activity::Connecting;
        }
    }

    pub fn connect_ended(&mut self) {
        if self.activity == Activity::Connecting {
            self.activity = Activity::Idle;
        }
    }

    /// The task starts its wait after a refused radio configuration.
    pub fn radio_retry_started(&mut self) {
        debug_assert_ne!(
            self.activity,
            Activity::Joining,
            "radio retry during a join"
        );
        if self.activity != Activity::Joining {
            self.activity = Activity::RadioRetry;
        }
    }

    pub fn radio_retry_ended(&mut self) {
        if self.activity == Activity::RadioRetry {
            self.activity = Activity::Idle;
        }
    }

    /// A join request would be admitted now: the published join flag (`m1-setup-network` D5
    /// "Admission", R4). Beside [`ScanGate::is_idle`], not the same: no scan, join, attempt or
    /// radio retry runs and the scan cool-down is over (the driver may still be scanning, I16),
    /// but the 3 s scan spacing does not apply.
    pub fn join_idle(&self, now_ms: u64) -> bool {
        self.activity == Activity::Idle && self.connect_hold_until_ms(now_ms).is_none()
    }

    /// Decide on a join the task took from its slot.
    pub fn admit_join(&mut self, now_ms: u64) -> Admission {
        if !self.join_idle(now_ms) {
            return Admission::Busy;
        }
        self.activity = Activity::Joining;
        Admission::Run
    }

    /// The join admitted by [`ScanGate::admit_join`] ended, whatever the outcome.
    pub fn join_ended(&mut self) {
        if self.activity == Activity::Joining {
            self.activity = Activity::Idle;
        }
    }

    /// The first moment [`ScanGate::join_idle`] may turn true while the task is otherwise idle.
    pub fn join_next_deadline_ms(&self, now_ms: u64) -> Option<u64> {
        if self.activity == Activity::Idle {
            self.connect_hold_until_ms(now_ms)
        } else {
            None
        }
    }

    /// The first moment [`ScanGate::is_idle`] may turn true while the task is otherwise idle, so
    /// that it wakes to publish it; `None` when only an activity ending can change it.
    pub fn next_deadline_ms(&self, now_ms: u64) -> Option<u64> {
        (self.activity == Activity::Idle && now_ms < self.refuse_until_ms)
            .then_some(self.refuse_until_ms)
    }
}

/// One scan result, as stored for the reply: the SSID as the driver gave it (any bytes), the
/// signal and whether the network is open. The task stores only what `api::wifi_scan::select`
/// kept (visible, one per SSID, the 12 strongest), so the reply is rendered without a second
/// pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanEntry {
    ssid: [u8; SSID_BYTES],
    ssid_len: u8,
    pub rssi_dbm: i8,
    pub open: bool,
}

impl ScanEntry {
    /// `None` when the SSID is longer than 32 bytes (not a valid record).
    pub fn new(ssid: &[u8], rssi_dbm: i8, open: bool) -> Option<Self> {
        if ssid.len() > SSID_BYTES {
            return None;
        }
        let mut bytes = [0; SSID_BYTES];
        bytes[..ssid.len()].copy_from_slice(ssid);
        Some(ScanEntry {
            ssid: bytes,
            ssid_len: ssid.len() as u8,
            rssi_dbm,
            open,
        })
    }

    pub fn ssid(&self) -> &[u8] {
        &self.ssid[..usize::from(self.ssid_len)]
    }
}

/// What the task answered a numbered request with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanAnswer {
    /// The entries of the mailbox are the result.
    Done,
    /// 503 `busy`.
    Busy,
    /// 503 `scan_failed`.
    Failed,
}

/// The request was refused without reaching the task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

/// The hand-off between handlers (core 0, many) and the `wifi` task. Plain data: the firmware
/// boxes it on the heap at boot and wraps it in a critical-section mutex, so every method is one
/// short, await-free step.
///
/// Requests are numbered, and one is outstanding at a time: [`ScanMailbox::submit`] refuses while
/// the previous request is not released, so the one waiting handler is the one that submitted,
/// and the answer to it cannot be wiped by another (two waiters on one wake signal would pass it
/// back and forth and spin core 0). A handler reads only the answer that carries its own number
/// and releases its request when it ends, however it ends; an answer that arrives after its
/// handler gave up (6 s) carries a released number and is ignored.
#[derive(Debug)]
pub struct ScanMailbox {
    /// Published by the task: a request would be admitted.
    idle: bool,
    /// The depth-1 request slot: a number the task has not taken yet.
    pending: Option<u32>,
    /// The counter, and the number of the latest submitted request.
    next: u32,
    submitted: Option<u32>,
    answer: Option<(u32, ScanAnswer)>,
    entries: Vec<ScanEntry, SCAN_MAX_ENTRIES>,
}

impl Default for ScanMailbox {
    fn default() -> Self {
        Self::new()
    }
}

impl ScanMailbox {
    /// Starts `busy`: until the task has published its gate, no request is sent.
    pub const fn new() -> Self {
        ScanMailbox {
            idle: false,
            pending: None,
            next: 0,
            submitted: None,
            answer: None,
            entries: Vec::new(),
        }
    }

    /// A mailbox whose counter starts at `first` (tests of the counter's wrap).
    pub const fn starting_at(first: u32) -> Self {
        let mut mailbox = Self::new();
        mailbox.next = first;
        mailbox
    }

    // Task side.

    /// Publish the gate state (call whenever it may have changed).
    pub fn publish_idle(&mut self, idle: bool) {
        self.idle = idle;
    }

    /// The request waiting for the task, if any.
    pub fn take_request(&mut self) -> Option<u32> {
        self.pending.take()
    }

    /// Answer request `n` with no list. Ignored unless `n` is the latest submitted request.
    pub fn answer(&mut self, n: u32, answer: ScanAnswer) {
        if self.submitted == Some(n) {
            self.entries.clear();
            self.answer = Some((n, answer));
        }
    }

    /// Answer request `n` with a list (at most [`SCAN_MAX_ENTRIES`] taken, the task having
    /// selected them). Ignored unless `n` is the latest submitted request.
    pub fn answer_done(&mut self, n: u32, entries: impl IntoIterator<Item = ScanEntry>) {
        if self.submitted == Some(n) {
            self.entries.clear();
            self.entries
                .extend(entries.into_iter().take(SCAN_MAX_ENTRIES));
            self.answer = Some((n, ScanAnswer::Done));
        }
    }

    // Handler side.

    /// Send a request: refused (503 `busy`) at once when the task has not published `idle`, when
    /// its slot is full or when the previous request is not released yet (its handler has not
    /// read its answer); otherwise the new request's number.
    pub fn submit(&mut self) -> Result<u32, Refused> {
        if !self.idle || self.pending.is_some() || self.submitted.is_some() {
            return Err(Refused);
        }
        let n = self.next;
        self.next = self.next.wrapping_add(1);
        self.submitted = Some(n);
        self.pending = Some(n);
        self.answer = None;
        self.entries.clear();
        Ok(n)
    }

    /// The answer to request `n`, with its list, once the task has given it.
    pub fn reply_for(&self, n: u32) -> Option<(ScanAnswer, &[ScanEntry])> {
        match self.answer {
            Some((m, a)) if m == n => Some((a, &self.entries)),
            _ => None,
        }
    }

    /// The handler is done with request `n` (it read the answer, its 6 s passed, or it was
    /// dropped): a request the task has not taken is withdrawn so that no scan runs for nobody,
    /// the answer is cleared and the next request may be submitted. Ignored for another number.
    pub fn release(&mut self, n: u32) {
        if self.submitted == Some(n) {
            self.submitted = None;
            self.pending = None;
            self.answer = None;
            self.entries.clear();
        }
    }
}
