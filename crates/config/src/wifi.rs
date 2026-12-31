//! Wi-Fi link policy (change `m1-firmware-integration`, design D10, task 4.1): when the station
//! tries to connect, when the provisioning access point comes up and when it goes away. Sans-IO:
//! the firmware's `wifi` task owns the radio, feeds events in and performs the [`Action`]s.
//!
//! Rules (spec `network`):
//! - a stored SSID: station only; retries back off 1, 2, 4, 8, 10, 10 ... s; while a client is
//!   associated to the access point they slow to one attempt per 60 s (an attempt can move the
//!   radio channel and drop the setup client);
//! - no stored SSID: access point **and** an idle station, from the start (`m1-web-ui` design
//!   D10 option A, task 3.3: a scan needs the station side, and switching the mode later would
//!   drop the setup phone), and no station attempt ever;
//! - a stored SSID and no station connection for 60 s: access point **and** station, retries
//!   go on; the access point stops when the station connects;
//! - a request from the board's button opens a window of [`AP_WINDOW_MS`] in which the access
//!   point is up and stays up, station connected or not (`m4-physical-recovery` design D2);
//! - whenever the access point is up the radio mode is access point and station: there is no
//!   access-point-only mode (invariant F-I7, so [`Radio`] has no such variant).
//!
//! The Wi-Fi scan's gate and mailbox ([`ScanGate`], [`ScanMailbox`]) are in [`scan`]: they decide
//! when the radio owner may scan and when a due station attempt waits, and never change the
//! policy's timers or the radio mode.
//!
//! Time is injected (`now_ms`, monotonic). No password passes through here.

pub mod join;
pub mod scan;

pub use join::{
    ConnectFailure, JoinDriver, JoinEnd, JoinMailbox, JoinReason, JoinState, JoinStatus, JoinStep,
    Ssid, StageTry, Take, TakeState, UnattendedRestart, JOIN_ADDRESS_TIMEOUT_MS,
    JOIN_CONNECT_TIMEOUT_MS, JOIN_DISCONNECT_MS, JOIN_GRACE_MS, JOIN_LOCK_WINDOW_MS,
    JOIN_OUTCOME_BOUND_MS, JOIN_STAGE_RETRY_MS, JOIN_VERDICT_TIMEOUT_MS, TAKE_HISTORY,
};
pub use scan::{
    Activity, Admission, Refused, ScanAnswer, ScanEnd, ScanEntry, ScanGate, ScanMailbox,
    ScanVerdict, SCAN_BOUND_MS, SCAN_COOLDOWN_MS, SCAN_DRIVER_MAX_ENTRIES, SCAN_MAX_ENTRIES,
    SCAN_MIN_MS, SCAN_REPLY_BOUND_MS, SCAN_SPACING_MS,
};

/// First delay after a failed attempt, doubled up to [`STA_BACKOFF_MAX_MS`].
pub const STA_BACKOFF_FIRST_MS: u64 = 1_000;
/// "Backoff of at most 10 s between attempts" (spec `network`).
pub const STA_BACKOFF_MAX_MS: u64 = 10_000;
/// At most one attempt per this long while an access-point client is associated.
pub const STA_AP_CLIENT_RETRY_MS: u64 = 60_000;
/// Station outage after which the access point starts (a stored SSID).
pub const AP_FALLBACK_MS: u64 = 60_000;
/// At most this many AP clients: setup is one phone, and a bystander who knows the default
/// password cannot take every slot or grow the driver's per-client heap without bound. It matches
/// the 4 leases of the AP's DHCP server. The client count is capped at it too, so a leave missed
/// during a scan or a connect attempt cannot grow it past what the radio admits.
pub const AP_MAX_CLIENTS: u16 = 4;
/// After a join made with the access point up, the unit restarts this long after the join
/// (`m1-setup-network` design D6, owner decision Q1).
pub const SETUP_RESTART_MS: u64 = 300_000;
/// How long the access point asked for from the board stays, from the latest request applied.
pub const AP_WINDOW_MS: u64 = 300_000;
/// A request from the board that waited longer than this for the radio is dropped.
pub const ACCESS_REQUEST_MAX_AGE_MS: u64 = 30_000;
/// How often a window that ended under a hold, or a restart due during an update, is looked at
/// again: the end of either gives no event.
const HELD_RECHECK_MS: u64 = 1_000;

/// What the radio must be configured as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radio {
    StationOnly,
    /// The access point and the station interface. The station is the stored network, retrying,
    /// or idle (never asked to connect) when no SSID is stored.
    ApAndStation,
}

/// What the owner of the radio does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Nothing due; wait for [`WifiPolicy::next_deadline_ms`] or an event.
    Wait,
    /// Configure the radio as asked, then call [`WifiPolicy::radio_applied`] (or, when the
    /// radio refused, retry later: `poll` asks again).
    ApplyRadio(Radio),
    /// Start one station connection attempt, then report it with
    /// [`WifiPolicy::station_connected`] or [`WifiPolicy::station_failed`].
    Connect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    Down,
    /// An attempt is in flight (between `poll` returning `Connect` and the outcome).
    Connecting,
    Up,
}

#[derive(Clone, Debug)]
pub struct WifiPolicy {
    has_ssid: bool,
    /// The radio configuration wanted now, and whether the radio has it.
    want: Radio,
    applied: Option<Radio>,
    link: Link,
    /// Start of the current station outage (boot, or the last loss).
    down_since_ms: u64,
    /// End of the last failed attempt, and the backoff that follows it.
    failed_at_ms: u64,
    backoff_ms: u64,
    /// No attempt has failed in this outage yet: the first one is immediate.
    first_attempt: bool,
    ap_clients: u16,
    /// A setup join succeeded with the access point up: it stays until a restart (design D6).
    keep_ap: bool,
    /// Monotonic time of the unattended restart after such a join. RAM only: a restart clears it.
    restart_due_ms: Option<u64>,
    /// The delay of that restart: [`SETUP_RESTART_MS`], shorter only on test images.
    setup_restart_ms: u64,
    /// End of the window of the access point asked for from the board, `None` when there is
    /// none. RAM only.
    window_end_ms: Option<u64>,
    /// The length of that window: [`AP_WINDOW_MS`], shorter only on test images.
    window_ms: u64,
    /// An update or a reset is under way: an ended window waits.
    held: bool,
}

impl WifiPolicy {
    /// A boot: the radio is not configured yet.
    pub fn new(now_ms: u64, has_ssid: bool) -> Self {
        WifiPolicy {
            has_ssid,
            want: if has_ssid {
                Radio::StationOnly
            } else {
                Radio::ApAndStation
            },
            applied: None,
            link: Link::Down,
            down_since_ms: now_ms,
            failed_at_ms: now_ms,
            backoff_ms: STA_BACKOFF_FIRST_MS,
            first_attempt: true,
            ap_clients: 0,
            keep_ap: false,
            restart_due_ms: None,
            setup_restart_ms: SETUP_RESTART_MS,
            window_end_ms: None,
            window_ms: AP_WINDOW_MS,
            held: false,
        }
    }

    pub fn radio(&self) -> Radio {
        self.want
    }

    pub fn station_up(&self) -> bool {
        self.link == Link::Up
    }

    pub fn ap_clients(&self) -> u16 {
        self.ap_clients
    }

    /// True when the access point is wanted and the radio has it.
    pub fn ap_up(&self) -> bool {
        self.applied == Some(self.want) && self.want == Radio::ApAndStation
    }

    /// The radio has the wanted configuration.
    pub fn radio_applied(&mut self) {
        self.applied = Some(self.want);
    }

    /// The radio may no longer have the wanted configuration (a join's restore was refused,
    /// `m1-setup-network` D5 step 7): the next `poll` asks for it again, and a refusal then waits
    /// the usual radio retry.
    pub fn radio_unapplied(&mut self) {
        self.applied = None;
    }

    /// The delay of the unattended restart after a setup join, for the joins that follow
    /// (test images only: the `/debug/join-restart-delay` hook, `m1-setup-network` task 3.5).
    /// Never above [`SETUP_RESTART_MS`].
    pub fn set_setup_restart_ms(&mut self, delay_ms: u64) {
        self.setup_restart_ms = delay_ms.min(SETUP_RESTART_MS);
    }

    /// The length of the windows opened from here on (test images only: the `/debug/ap-window`
    /// hook). Never above [`AP_WINDOW_MS`].
    pub fn set_ap_window_ms(&mut self, window_ms: u64) {
        self.window_ms = window_ms.min(AP_WINDOW_MS);
    }

    /// The board's button asked at `asked_ms` for the access point (`m4-physical-recovery` design
    /// D2): it is up until [`AP_WINDOW_MS`] after `now_ms`. A later request moves that end. False,
    /// with nothing changed, when the request waited for more than
    /// [`ACCESS_REQUEST_MAX_AGE_MS`]. Not to be asked during an attempt or a join, nor while
    /// something holds the radio.
    pub fn open_ap_window(&mut self, asked_ms: u64, now_ms: u64) -> bool {
        if now_ms.saturating_sub(asked_ms) > ACCESS_REQUEST_MAX_AGE_MS {
            return false;
        }
        self.window_end_ms = Some(now_ms.saturating_add(self.window_ms));
        if self.want == Radio::StationOnly {
            self.change_mode(now_ms, Radio::ApAndStation);
        }
        true
    }

    /// Whether something holds the radio as it is (an update, a reset, a pending restart), to be
    /// said before each [`WifiPolicy::poll`]: a window that ends then is closed once it is over.
    pub fn set_held(&mut self, held: bool) {
        self.held = held;
    }

    /// The radio refused a configuration, which leaves the driver stopped. A window from the
    /// board is dropped. True when that changes what is wanted: the station's configuration is
    /// then to be applied at once; otherwise the refused one is asked for again.
    pub fn radio_refused(&mut self, now_ms: u64) -> bool {
        self.applied = None;
        let restore = self.window_end_ms.take().is_some() && self.has_ssid && !self.keep_ap;
        if restore {
            self.change_mode(now_ms, Radio::StationOnly);
        }
        restore
    }

    /// A change of radio mode stops and starts Wi-Fi: no client stays, and a connected station
    /// is a new outage, with its own clock.
    fn change_mode(&mut self, now_ms: u64, radio: Radio) {
        self.want = radio;
        self.ap_clients = 0;
        if self.link == Link::Up {
            self.down_since_ms = now_ms;
            self.first_attempt = true;
            self.backoff_ms = STA_BACKOFF_FIRST_MS;
        }
        self.link = Link::Down;
    }

    /// An ended window: the access point stops at once when the station is connected, else by the
    /// ordinary rule when it connects.
    fn close_due_window(&mut self, now_ms: u64) {
        if self.window_end_ms.is_none_or(|end| now_ms < end) {
            return;
        }
        if self.held {
            self.window_end_ms = Some(now_ms.saturating_add(HELD_RECHECK_MS));
            return;
        }
        self.window_end_ms = None;
        if self.link == Link::Up && !self.keep_ap {
            self.change_mode(now_ms, Radio::StationOnly);
        }
    }

    pub fn ap_client_joined(&mut self) {
        self.ap_clients = self.ap_clients.saturating_add(1).min(AP_MAX_CLIENTS);
    }

    pub fn ap_client_left(&mut self) {
        self.ap_clients = self.ap_clients.saturating_sub(1);
    }

    /// The station associated. If the access point was up it stops, unless a setup join kept it
    /// (`keep_ap`: until the restart) or a window from the board is open: the radio is asked to
    /// become station only, and that restart drops the association.
    pub fn station_connected(&mut self, now_ms: u64) {
        self.backoff_ms = STA_BACKOFF_FIRST_MS;
        self.first_attempt = true;
        self.link = Link::Up;
        if self.want == Radio::ApAndStation && !self.keep_ap && self.window_end_ms.is_none() {
            self.change_mode(now_ms, Radio::StationOnly);
        }
    }

    /// A Wi-Fi join succeeded (`m1-setup-network` D5 step 6): [`WifiPolicy::setup_joined`] when
    /// the access point is up, the plain association otherwise (no restart, nothing else).
    pub fn join_succeeded(&mut self, now_ms: u64) {
        if self.ap_up() {
            self.setup_joined(now_ms);
        } else {
            self.has_ssid = true;
            self.station_connected(now_ms);
        }
    }

    /// A join made while the access point is up succeeded: the SSID is now stored, the station
    /// link is up, the access point is kept (it stops at the restart, not at the association) and
    /// the unattended restart is due [`SETUP_RESTART_MS`] from now; a later success resets it.
    pub fn setup_joined(&mut self, now_ms: u64) {
        self.has_ssid = true;
        self.keep_ap = true;
        self.restart_due_ms = Some(now_ms.saturating_add(self.setup_restart_ms));
        self.backoff_ms = STA_BACKOFF_FIRST_MS;
        self.first_attempt = true;
        self.link = Link::Up;
    }

    /// A join failed (D5 step 7): the policy is left as it was, the way a scan leaves it, except
    /// that a station that was up before the join is reported lost, so it reconnects at once and
    /// the fallback access point is due 60 s later.
    pub fn join_failed(&mut self, now_ms: u64, station_was_up: bool) {
        if station_was_up {
            self.station_failed(now_ms);
        }
    }

    /// When the unattended restart is due, `None` when none is scheduled.
    pub fn restart_due_ms(&self) -> Option<u64> {
        self.restart_due_ms
    }

    /// A token once when the unattended restart is due at `now_ms`; the caller then requests it
    /// with `restart::request_unattended()` (not `request()`: design D6, S1). The
    /// task asks only between joins, so a join running at the deadline delays it (R9). `updating`: a
    /// firmware update runs, by file or by download. The restart would cut it, so it is looked at
    /// again a second later. A factory reset is not an update: one that stalls must not keep the
    /// restart away.
    pub fn take_restart_due(&mut self, now_ms: u64, updating: bool) -> Option<UnattendedRestart> {
        match self.restart_due_ms {
            Some(due) if now_ms >= due && updating => {
                self.restart_due_ms = Some(now_ms.saturating_add(HELD_RECHECK_MS));
                None
            }
            Some(due) if now_ms >= due => {
                self.restart_due_ms = None;
                Some(UnattendedRestart::new())
            }
            _ => None,
        }
    }

    /// Any restart was requested (the installer's, for one): the timed one is not needed.
    pub fn restart_requested(&mut self) {
        self.restart_due_ms = None;
    }

    /// An attempt failed, or the connected station lost its network (a new outage: the first
    /// retry is due at once and the access point 60 s from now).
    pub fn station_failed(&mut self, now_ms: u64) {
        if self.link == Link::Up {
            self.down_since_ms = now_ms;
            self.first_attempt = true;
            self.backoff_ms = STA_BACKOFF_FIRST_MS;
        } else if self.link == Link::Connecting {
            self.failed_at_ms = now_ms;
            self.backoff_ms = if self.first_attempt {
                STA_BACKOFF_FIRST_MS
            } else {
                (self.backoff_ms * 2).min(STA_BACKOFF_MAX_MS)
            };
            self.first_attempt = false;
        }
        self.link = Link::Down;
    }

    /// The delay after the last failed attempt.
    fn retry_delay_ms(&self) -> u64 {
        if self.ap_clients > 0 {
            STA_AP_CLIENT_RETRY_MS
        } else {
            self.backoff_ms
        }
    }

    fn next_attempt_ms(&self) -> u64 {
        if self.first_attempt {
            self.down_since_ms
        } else {
            self.failed_at_ms.saturating_add(self.retry_delay_ms())
        }
    }

    fn ap_due_ms(&self) -> u64 {
        self.down_since_ms.saturating_add(AP_FALLBACK_MS)
    }

    /// What to do at `now_ms`; call after every event and at every deadline.
    pub fn poll(&mut self, now_ms: u64) -> Action {
        self.close_due_window(now_ms);
        if self.applied != Some(self.want) {
            return Action::ApplyRadio(self.want);
        }
        if !self.has_ssid {
            return Action::Wait;
        }
        match self.link {
            Link::Up | Link::Connecting => Action::Wait,
            Link::Down => {
                if self.want == Radio::StationOnly && now_ms >= self.ap_due_ms() {
                    self.want = Radio::ApAndStation;
                    return Action::ApplyRadio(self.want);
                }
                if now_ms >= self.next_attempt_ms() {
                    self.link = Link::Connecting;
                    return Action::Connect;
                }
                Action::Wait
            }
        }
    }

    /// The first moment `poll` or [`WifiPolicy::take_restart_due`] may have something to do,
    /// `None` when only an event can change it. A scheduled unattended restart is included, so a
    /// loop that sleeps until this moment cannot miss it: when woken, the task calls
    /// `take_restart_due` (between joins) as well as `poll`, or the loop would spin on a due
    /// deadline.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        [
            self.link_deadline_ms(),
            self.restart_due_ms,
            self.window_end_ms,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn link_deadline_ms(&self) -> Option<u64> {
        if self.applied != Some(self.want) {
            return Some(0);
        }
        if !self.has_ssid || self.link != Link::Down {
            return None;
        }
        let attempt = self.next_attempt_ms();
        if self.want == Radio::StationOnly {
            Some(attempt.min(self.ap_due_ms()))
        } else {
            Some(attempt)
        }
    }
}
