//! The live Wi-Fi join (change `m1-setup-network`, design D5, tasks 2.1 and 2.3), sans-IO like
//! the policy and the scan gate beside it.
//!
//! - [`JoinMailbox`] is the hand-off between the HTTP handler and the `wifi` task: a depth-1
//!   numbered request slot that holds the candidate credentials in place (they never leave the
//!   heap slot, design D8 R7), the published join flag and the numbered outcome (`joining` then
//!   `joined` or `failed(reason)`). Numbers start at 1 (the API's minimum) and skip 0 on wrap.
//! - [`JoinDriver`] is steps 1 to 7 of D5 as a pure state machine. It returns a [`JoinStep`] for the
//!   glue to perform and is fed the result as an event, with the time injected; the glue owns the
//!   radio and the store. It never sees a password.
//!
//! The glue's contract, which the tests' model glue follows:
//! - perform the [`JoinStep`] returned; feed its result to the matching `JoinDriver::*` method,
//!   or, when [`JoinDriver::deadline_ms`] passes first, call [`JoinDriver::tick`] and drop the
//!   pending operation. Ties at a bound go to the bound whichever way they arrive;
//! - [`JoinStep::SetCandidate`] is synchronous: `set_config` is called and
//!   [`JoinDriver::config_set`] fed before any `.await`, so that phase needs no deadline;
//! - [`JoinStep::Stage`] is one operation: try the PUT lock for at most `lock_window_ms` (it
//!   bounds itself, so no driver deadline runs meanwhile), then reset the result slot and stage
//!   the Wi-Fi-only `SystemUpdate` with no `.await` between them (safety review 0.9 S3), so a
//!   completion of an earlier write can never be read as this join's verdict. A `Staged` is
//!   always fed, however late: the write will end, so it is never reported as not saved;
//! - a station address is accepted only once the glue has reported, with
//!   [`JoinDriver::address_cleared`], that the network stack saw the station's link down after the
//!   previous network was left (at the end of the disconnect, before the candidate's configuration,
//!   or while it waits for the address): the stack drops the old lease and restarts DHCP only when
//!   it sees the link change, so without that an address, present or renewed later, could be the
//!   previous network's (I7). A disconnect that reaches its bound without that report ends the join
//!   `Failed`;
//! - during a join the policy starts no station attempt and no access-point fallback (the task
//!   is inside the join; group 3 must not run `poll` meanwhile), and the gate stays `Joining`;
//! - the handler's drop guard calls [`JoinMailbox::withdraw`] if its future is dropped (group 3);
//! - on [`JoinStep::Finish`], in this order: for `Joined`, [`JoinMailbox::finish_joined`] copies
//!   the candidate into the task's current credentials and then wipes it; for the others
//!   [`JoinMailbox::finish_failed`] or [`JoinMailbox::finish_unknown`] wipe it; then
//!   [`ScanGate::join_ended`](super::ScanGate::join_ended), the policy call and the radio
//!   restore (`Failed`: previous credentials, never the candidate). `RestartUnknown` carries the
//!   [`UnattendedRestart`] token: pass it to `restart::request_unattended()` (design D6, S1).

use heapless::Vec;

use super::scan::SSID_BYTES;
use super::{Admission, ScanGate};
use crate::Secret;

/// An SSID, at most 32 bytes.
pub type Ssid = Vec<u8, SSID_BYTES>;

/// Proof that an unattended restart is due or needed (the timed one after a setup join, or a
/// join whose store verdict was lost). The glue passes it to `restart::request_unattended()`,
/// the patient restart that waits for pending writes (design D6, safety review 0.9 S1): a
/// plain `restart::request()` would cut a user's Off at 2 s. Only this crate makes one.
#[must_use = "request the patient restart with it"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnattendedRestart(());

impl UnattendedRestart {
    pub(super) const fn new() -> Self {
        UnattendedRestart(())
    }
}

/// Through the station, wait this long after the take before touching the radio, so the 202 gets
/// out first (F39, invariant I4).
pub const JOIN_GRACE_MS: u64 = 1_000;
/// Disconnecting the station takes at most this long.
pub const JOIN_DISCONNECT_MS: u64 = 2_000;
/// `connect_async` is cut after this long (F33: esp-emu answers a wrong password after 20.9 s).
pub const JOIN_CONNECT_TIMEOUT_MS: u64 = 30_000;
/// The station's IPv4 address must come within this long.
pub const JOIN_ADDRESS_TIMEOUT_MS: u64 = 15_000;
/// The PUT lock and the staging must be done within this long (a manager `Busy` is retried).
pub const JOIN_LOCK_WINDOW_MS: u64 = 5_000;
/// A refused staging because of a manager `Busy` is retried after this long (F43).
pub const JOIN_STAGE_RETRY_MS: u64 = 100;
/// The store's verdict is awaited this long; past it the outcome is unknown.
pub const JOIN_VERDICT_TIMEOUT_MS: u64 = 10_000;
/// Every join ends, with an outcome or a restart request, at most this long after the take.
pub const JOIN_OUTCOME_BOUND_MS: u64 = JOIN_GRACE_MS
    + JOIN_DISCONNECT_MS
    + JOIN_CONNECT_TIMEOUT_MS
    + JOIN_ADDRESS_TIMEOUT_MS
    + JOIN_LOCK_WINDOW_MS
    + JOIN_VERDICT_TIMEOUT_MS;

/// Why a join failed (`info.network.join.reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinReason {
    NotFound,
    WrongPassword,
    NoAddress,
    NotSaved,
    Failed,
}

/// The state of the numbered join in `info.network.join`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinState {
    Joining,
    Joined,
    Failed(JoinReason),
}

/// `info.network.join`: the state of join `n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JoinStatus {
    pub n: u32,
    pub state: JoinState,
}

/// Why the station's connection attempt failed, as the driver reports it (F11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectFailure {
    NoAccessPointFound,
    AuthenticationFailed,
    HandshakeTimeout,
    FourWayHandshakeTimeout,
    Other,
}

impl ConnectFailure {
    /// F11, verified at L2 and L3. A real router refuses a wrong password in 7 s, esp-emu after
    /// 20.9 s (F33): both are `wrong_password`, so the bound must stay above 21 s.
    pub fn reason(self) -> JoinReason {
        match self {
            ConnectFailure::NoAccessPointFound => JoinReason::NotFound,
            ConnectFailure::AuthenticationFailed
            | ConnectFailure::HandshakeTimeout
            | ConnectFailure::FourWayHandshakeTimeout => JoinReason::WrongPassword,
            ConnectFailure::Other => JoinReason::Failed,
        }
    }
}

/// The glue's result of one staging attempt ([`JoinStep::Stage`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageTry {
    /// The write is staged; its verdict follows.
    Staged,
    /// The manager is busy with an earlier job (F43): retry within the window.
    Busy,
    /// The staging was refused (a factory reset in progress, an invalid record).
    Refused,
    /// The PUT lock was not obtained within the window.
    LockTimeout,
}

/// What the glue does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinStep {
    /// Nothing: wait for [`JoinDriver::deadline_ms`] (then [`JoinDriver::tick`]).
    Wait,
    /// Disconnect the station (at most [`JOIN_DISCONNECT_MS`]), then
    /// [`JoinDriver::disconnected`].
    Disconnect,
    /// `set_config` with the candidate station in the current mode, then
    /// [`JoinDriver::config_set`].
    SetCandidate,
    /// `connect_async`, cut at `timeout_ms`; then [`JoinDriver::connected`] or
    /// [`JoinDriver::connect_failed`].
    Connect { timeout_ms: u64 },
    /// Poll for a station IPv4 address every 250 ms for at most `timeout_ms`; then
    /// [`JoinDriver::address_found`].
    AwaitAddress { timeout_ms: u64 },
    /// Reset the result slot and stage the Wi-Fi-only update, one synchronous operation, after
    /// trying the PUT lock for at most `lock_window_ms`; then [`JoinDriver::stage_tried`].
    Stage { lock_window_ms: u64 },
    /// Await the store's verdict for at most `timeout_ms`; then [`JoinDriver::verdict`].
    AwaitVerdict { timeout_ms: u64 },
    /// The join is over.
    Finish(JoinEnd),
}

/// How a join ended, and what the glue then does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinEnd {
    /// The network is stored: the task's station credentials become the candidate, the policy
    /// gets `join_succeeded(now)`, and `joined` is published.
    Joined,
    /// Nothing was stored: disconnect if associated, `set_config` back to the previous
    /// credentials (never the candidate), publish `failed(reason)`, and when the station was up
    /// before the join `policy.join_failed(now, true)` (I8, I10).
    Failed {
        reason: JoinReason,
        /// The station was connected before the join.
        station_was_up: bool,
        /// The station is associated to the candidate now: disconnect it (a disconnect on a
        /// down station is harmless, so disconnect when in doubt).
        associated: bool,
    },
    /// The store gave no verdict in time: publish no outcome, request the patient restart with
    /// the token, and do not restore (the record decides after the restart, I8).
    RestartUnknown(UnattendedRestart),
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Idle,
    Grace {
        until: u64,
    },
    Disconnecting {
        until: u64,
    },
    SettingConfig,
    Connecting {
        until: u64,
    },
    Address {
        until: u64,
    },
    /// `retry_at`: waiting between two attempts; `None`: an attempt is in flight (the glue's
    /// lock try bounds itself, so no deadline runs).
    Staging {
        until: u64,
        retry_at: Option<u64>,
    },
    Verdict {
        until: u64,
    },
}

/// The join sequence of D5 steps 1 to 7. At most a few words of state (R7).
#[derive(Clone, Copy, Debug)]
pub struct JoinDriver {
    phase: Phase,
    station_up: bool,
    associated: bool,
    /// The network stack saw the station's link down (lease dropped) since the disconnect.
    address_cleared: bool,
}

impl Default for JoinDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl JoinDriver {
    pub const fn new() -> Self {
        JoinDriver {
            phase: Phase::Idle,
            station_up: false,
            associated: false,
            address_cleared: false,
        }
    }

    pub fn is_running(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    /// Step 1: the task took the request at `now_ms` and the gate admitted it. `station_up`: the
    /// station is connected now. Ignored (`Wait`) while a join is running. Through the station the first radio step waits [`JOIN_GRACE_MS`].
    pub fn start(&mut self, now_ms: u64, via_station: bool, station_up: bool) -> JoinStep {
        if self.is_running() {
            return JoinStep::Wait;
        }
        self.station_up = station_up;
        self.associated = false;
        self.address_cleared = false;
        if via_station {
            self.phase = Phase::Grace {
                until: now_ms.saturating_add(JOIN_GRACE_MS),
            };
            JoinStep::Wait
        } else {
            self.after_grace(now_ms)
        }
    }

    fn after_grace(&mut self, now_ms: u64) -> JoinStep {
        if self.station_up {
            self.phase = Phase::Disconnecting {
                until: now_ms.saturating_add(JOIN_DISCONNECT_MS),
            };
            JoinStep::Disconnect
        } else {
            self.set_candidate()
        }
    }

    /// `set_config` is synchronous and its result is fed before any `.await`, so this phase has
    /// no deadline.
    fn set_candidate(&mut self) -> JoinStep {
        self.phase = Phase::SettingConfig;
        JoinStep::SetCandidate
    }

    /// The first moment [`JoinDriver::tick`] has something to do, `None` when only an event can
    /// move the sequence.
    pub fn deadline_ms(&self) -> Option<u64> {
        match self.phase {
            Phase::Idle | Phase::SettingConfig => None,
            Phase::Staging { retry_at, .. } => retry_at,
            Phase::Grace { until }
            | Phase::Disconnecting { until }
            | Phase::Connecting { until }
            | Phase::Address { until }
            | Phase::Verdict { until } => Some(until),
        }
    }

    /// Time reached `now_ms`: act on every deadline that passed. Idempotent before the deadline.
    pub fn tick(&mut self, now_ms: u64) -> JoinStep {
        match self.phase {
            Phase::Grace { until } if now_ms >= until => self.after_grace(now_ms),
            // An address may be left from the previous network: it could not be told from the
            // candidate's (I7), so the join ends here and the previous network is restored.
            Phase::Disconnecting { until } if now_ms >= until => {
                if self.address_cleared {
                    self.set_candidate()
                } else {
                    self.fail(JoinReason::Failed)
                }
            }
            Phase::Connecting { until } if now_ms >= until => self.fail(JoinReason::Failed),
            Phase::Address { until } if now_ms >= until => self.fail(JoinReason::NoAddress),
            // Between two attempts only: an attempt in flight is bounded by its own lock window.
            Phase::Staging {
                until,
                retry_at: Some(retry),
            } if now_ms >= retry => {
                if now_ms >= until {
                    self.fail(JoinReason::NotSaved)
                } else {
                    self.phase = Phase::Staging {
                        until,
                        retry_at: None,
                    };
                    JoinStep::Stage {
                        lock_window_ms: until - now_ms,
                    }
                }
            }
            Phase::Verdict { until } if now_ms >= until => {
                self.phase = Phase::Idle;
                JoinStep::Finish(JoinEnd::RestartUnknown(UnattendedRestart::new()))
            }
            _ => JoinStep::Wait,
        }
    }

    /// The station is disconnected (step 1).
    pub fn disconnected(&mut self, now_ms: u64) -> JoinStep {
        match self.phase {
            Phase::Disconnecting { until } if now_ms < until => self.set_candidate(),
            Phase::Disconnecting { .. } => self.tick(now_ms),
            _ => JoinStep::Wait,
        }
    }

    /// The network stack saw the station's link down, so it dropped any lease of the previous
    /// network (module doc). Ignored before the disconnect (the grace), outside a join and once the
    /// address step is over.
    pub fn address_cleared(&mut self) {
        if matches!(
            self.phase,
            Phase::Disconnecting { .. }
                | Phase::SettingConfig
                | Phase::Connecting { .. }
                | Phase::Address { .. }
        ) {
            self.address_cleared = true;
        }
    }

    /// Step 2: the radio took the candidate configuration (`ok`), or refused it.
    pub fn config_set(&mut self, now_ms: u64, ok: bool) -> JoinStep {
        if !matches!(self.phase, Phase::SettingConfig) {
            return JoinStep::Wait;
        }
        if !ok {
            return self.fail(JoinReason::Failed);
        }
        self.phase = Phase::Connecting {
            until: now_ms.saturating_add(JOIN_CONNECT_TIMEOUT_MS),
        };
        JoinStep::Connect {
            timeout_ms: JOIN_CONNECT_TIMEOUT_MS,
        }
    }

    /// Step 3: the station associated.
    pub fn connected(&mut self, now_ms: u64) -> JoinStep {
        match self.phase {
            // A result at or after the bound is a timeout: the bound wins a tie.
            Phase::Connecting { until } if now_ms < until => {
                self.associated = true;
                self.phase = Phase::Address {
                    until: now_ms.saturating_add(JOIN_ADDRESS_TIMEOUT_MS),
                };
                JoinStep::AwaitAddress {
                    timeout_ms: JOIN_ADDRESS_TIMEOUT_MS,
                }
            }
            Phase::Connecting { .. } => self.tick(now_ms),
            _ => JoinStep::Wait,
        }
    }

    /// Step 3: the connection attempt failed.
    pub fn connect_failed(&mut self, now_ms: u64, why: ConnectFailure) -> JoinStep {
        match self.phase {
            Phase::Connecting { until } if now_ms < until => self.fail(why.reason()),
            Phase::Connecting { .. } => self.tick(now_ms),
            _ => JoinStep::Wait,
        }
    }

    /// Step 4: the station has an IPv4 address. Only now is the store tried (I7). An address found
    /// before [`JoinDriver::address_cleared`] may be the previous network's: it is not taken, and
    /// the address step goes on until its bound.
    pub fn address_found(&mut self, now_ms: u64) -> JoinStep {
        match self.phase {
            Phase::Address { until } if now_ms < until && !self.address_cleared => {
                JoinStep::AwaitAddress {
                    timeout_ms: until - now_ms,
                }
            }
            Phase::Address { until } if now_ms < until => {
                let until = now_ms.saturating_add(JOIN_LOCK_WINDOW_MS);
                self.phase = Phase::Staging {
                    until,
                    retry_at: None,
                };
                JoinStep::Stage {
                    lock_window_ms: JOIN_LOCK_WINDOW_MS,
                }
            }
            Phase::Address { .. } => self.tick(now_ms),
            _ => JoinStep::Wait,
        }
    }

    /// Step 5: the result of one [`JoinStep::Stage`]. A write that was staged is awaited whatever the
    /// time: it will end, so it is never reported as not saved.
    pub fn stage_tried(&mut self, now_ms: u64, result: StageTry) -> JoinStep {
        // Only the result of the attempt in flight counts, not one during the retry gap.
        let Phase::Staging {
            until,
            retry_at: None,
        } = self.phase
        else {
            return JoinStep::Wait;
        };
        match result {
            StageTry::Staged => {
                self.phase = Phase::Verdict {
                    until: now_ms.saturating_add(JOIN_VERDICT_TIMEOUT_MS),
                };
                JoinStep::AwaitVerdict {
                    timeout_ms: JOIN_VERDICT_TIMEOUT_MS,
                }
            }
            StageTry::Busy => {
                let retry = now_ms.saturating_add(JOIN_STAGE_RETRY_MS);
                if retry >= until {
                    self.fail(JoinReason::NotSaved)
                } else {
                    self.phase = Phase::Staging {
                        until,
                        retry_at: Some(retry),
                    };
                    JoinStep::Wait
                }
            }
            StageTry::Refused | StageTry::LockTimeout => self.fail(JoinReason::NotSaved),
        }
    }

    /// Step 5: the store's verdict. `written`: the record was written. A verdict at or after the
    /// bound counts as lost (the restart is safe either way).
    pub fn verdict(&mut self, now_ms: u64, written: bool) -> JoinStep {
        match self.phase {
            Phase::Verdict { until } if now_ms < until => {
                if written {
                    self.phase = Phase::Idle;
                    JoinStep::Finish(JoinEnd::Joined)
                } else {
                    self.fail(JoinReason::NotSaved)
                }
            }
            Phase::Verdict { .. } => self.tick(now_ms),
            _ => JoinStep::Wait,
        }
    }

    /// Step 7. Reached only before a write was staged, or after the store refused it: the stored
    /// record is the previous one (I8).
    fn fail(&mut self, reason: JoinReason) -> JoinStep {
        self.phase = Phase::Idle;
        JoinStep::Finish(JoinEnd::Failed {
            reason,
            station_was_up: self.station_up,
            associated: self.associated,
        })
    }
}

/// What the handler sees of its request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeState {
    /// Not taken yet.
    Waiting,
    /// The task took it: answer 202.
    Taken,
    /// Refused by the task: no password for this SSID (422 `invalid_field` `wifi_psk`, I17).
    NeedsPsk,
    /// Refused by the task's gate: 503 `busy`.
    Busy,
    /// Neither taken nor refused, as far as the mailbox knows: withdrawn, or older than the
    /// [`TAKE_HISTORY`] latest numbers. Answer 503 `busy`: a 202 is given only for a number the
    /// task is known to have taken (safety review 6.2 M1).
    Gone,
}

/// How many of the latest request numbers keep their take outcome once they left the slot. A
/// refused request is reclaimed by the next `submit`, and a join can end before its handler is
/// polled, so the outcome of a number must outlive the slot; 32 numbers fit in one `u32` mask.
pub const TAKE_HISTORY: u32 = 32;

/// The take outcome of the [`TAKE_HISTORY`] latest numbers: bit `i` is the number issued `i`
/// numbers before the latest one. At most one bit of a position is set, once, at the take.
#[derive(Clone, Copy, Debug)]
struct History {
    taken: u32,
    needs_psk: u32,
    busy: u32,
}

impl History {
    /// A new number was issued: every recorded one gets one older, the oldest is forgotten.
    fn age_one(&mut self) {
        self.taken <<= 1;
        self.needs_psk <<= 1;
        self.busy <<= 1;
    }

    fn record(&mut self, age: u32, state: TakeState) {
        let Some(bit) = 1u32.checked_shl(age) else {
            return;
        };
        match state {
            TakeState::Taken => self.taken |= bit,
            TakeState::NeedsPsk => self.needs_psk |= bit,
            TakeState::Busy => self.busy |= bit,
            TakeState::Waiting | TakeState::Gone => {}
        }
    }

    fn get(&self, age: u32) -> TakeState {
        let Some(bit) = 1u32.checked_shl(age) else {
            return TakeState::Gone;
        };
        if self.taken & bit != 0 {
            TakeState::Taken
        } else if self.needs_psk & bit != 0 {
            TakeState::NeedsPsk
        } else if self.busy & bit != 0 {
            TakeState::Busy
        } else {
            TakeState::Gone
        }
    }
}

/// What the task took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    Run { n: u32, via_station: bool },
    Refused { n: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotState {
    Free,
    Pending,
    /// The take was refused; the handler reads why and releases, or the next `submit` reclaims.
    Refused(TakeState),
    Running,
}

/// The one request slot. The password lives in `psk` from `submit` to the end of the join and
/// is never moved out (I13); a request without a password has `psk_given == false` until the
/// take fills it from the task's own credentials.
#[derive(Debug)]
struct Slot {
    state: SlotState,
    n: u32,
    via_station: bool,
    psk_given: bool,
    ssid: Ssid,
    psk: Secret<63>,
}

impl Slot {
    fn clear(&mut self) {
        self.psk.wipe();
        self.ssid.clear();
        self.state = SlotState::Free;
    }
}

/// The hand-off between handlers (core 0, many) and the `wifi` task. Plain data: the firmware
/// boxes it on the heap at boot behind a critical-section mutex, so every method is one short,
/// await-free step. One request is outstanding at a time.
///
/// The slot frees itself: a refused request is reclaimed by the next [`JoinMailbox::submit`]
/// (so a handler that never reads its refusal cannot hold the route at 503 until a restart), a
/// pending one by [`JoinMailbox::withdraw`] (the handler's drop guard, a group 3 rule), a running
/// one by the join's end. The take outcome of a number outlives the slot ([`TAKE_HISTORY`]), so a
/// handler polled late still reads what happened to its own request.
#[derive(Debug)]
pub struct JoinMailbox {
    /// Published by the task: a join would be admitted ([`ScanGate::join_idle`]).
    idle: bool,
    slot: Slot,
    /// The next number: 1 and up, 0 is skipped on wrap (the API's minimum is 1). Requests that
    /// were withdrawn or refused consume numbers too.
    next: u32,
    /// The take outcome of the latest numbers, kept after they left the slot.
    history: History,
    status: Option<JoinStatus>,
}

impl Default for JoinMailbox {
    fn default() -> Self {
        Self::new()
    }
}

impl JoinMailbox {
    /// Starts `busy`: until the task has published its gate, no request is sent.
    pub const fn new() -> Self {
        JoinMailbox {
            idle: false,
            slot: Slot {
                state: SlotState::Free,
                n: 0,
                via_station: false,
                psk_given: false,
                ssid: Vec::new(),
                psk: Secret::empty(),
            },
            next: 1,
            history: History {
                taken: 0,
                needs_psk: 0,
                busy: 0,
            },
            status: None,
        }
    }

    /// A mailbox whose counter starts at `first` (tests of the counter's wrap; 0 becomes 1).
    pub const fn starting_at(first: u32) -> Self {
        let mut mailbox = Self::new();
        mailbox.next = if first == 0 { 1 } else { first };
        mailbox
    }

    fn advance(&mut self) -> u32 {
        let n = self.next;
        self.next = match n.wrapping_add(1) {
            0 => 1,
            m => m,
        };
        self.history.age_one();
        n
    }

    /// How many numbers were issued after `n` (0 for the latest), counting on the 1-based wrap.
    fn age(&self, n: u32) -> u32 {
        let latest = match self.next {
            1 => u32::MAX,
            next => next - 1,
        };
        let age = latest.wrapping_sub(n);
        // Crossing the wrap skips 0, one number fewer.
        if n > latest {
            age.wrapping_sub(1)
        } else {
            age
        }
    }

    // Handler side.

    /// Send a request: `None` (503 `busy`) at once when the task has not published `idle`, when
    /// the slot holds a pending or running request, or when the SSID exceeds 32 bytes or the
    /// password 63 (the caller validated them already). A refused request left in the slot is
    /// reclaimed. `psk: None` keeps the current password, accepted by the task only for the
    /// current SSID. Nothing is copied into the slot before every check passed.
    pub fn submit(&mut self, via_station: bool, ssid: &[u8], psk: Option<&[u8]>) -> Option<u32> {
        if !self.idle || ssid.len() > SSID_BYTES || psk.is_some_and(|p| p.len() > 63) {
            return None;
        }
        match self.slot.state {
            SlotState::Free => {}
            SlotState::Refused(_) => self.slot.clear(),
            SlotState::Pending | SlotState::Running => return None,
        }
        let n = self.advance();
        self.slot.n = n;
        self.slot.via_station = via_station;
        self.slot.psk_given = psk.is_some();
        self.slot.ssid.clear();
        let _ = self.slot.ssid.extend_from_slice(ssid);
        let _ = self.slot.psk.set(psk.unwrap_or(&[]));
        self.slot.state = SlotState::Pending;
        Some(n)
    }

    /// The state of request `n` as the handler sees it. Once `n` has left the slot (its join
    /// ended, its refusal was reclaimed by a later `submit`, it was withdrawn), its take outcome
    /// comes from the history: `Taken` only if the task took it (safety review 6.2 M1).
    pub fn take_state(&self, n: u32) -> TakeState {
        if self.slot.n == n {
            match self.slot.state {
                SlotState::Pending => return TakeState::Waiting,
                SlotState::Running => return TakeState::Taken,
                SlotState::Refused(why) => return why,
                SlotState::Free => {}
            }
        }
        self.history.get(self.age(n))
    }

    /// The handler gives up waiting for the take (its 2 s, or it was dropped): `true` when the
    /// request was withdrawn before the task took it (503 `busy`, nothing runs), `false` when it
    /// was taken (202, the join runs) or already ended (202). A refusal it did not read is freed.
    pub fn withdraw(&mut self, n: u32) -> bool {
        if self.slot.n == n && matches!(self.slot.state, SlotState::Pending | SlotState::Refused(_))
        {
            self.slot.clear();
            return true;
        }
        false
    }

    /// The handler read a refusal: free the slot. Ignored for another number.
    pub fn release(&mut self, n: u32) {
        if self.slot.n == n && matches!(self.slot.state, SlotState::Refused(_)) {
            self.slot.clear();
        }
    }

    /// `info.network.join`: the latest join's number and state.
    pub fn status(&self) -> Option<JoinStatus> {
        self.status
    }

    // Task side.

    /// Publish the gate's join flag (call whenever it may have changed).
    pub fn publish_idle(&mut self, idle: bool) {
        self.idle = idle;
    }

    /// Take the waiting request, if any. A request without a password for an SSID other than the
    /// task's current one is refused (I17), the check made here where the password is used; one
    /// the gate does not admit is refused `busy`. Otherwise the join is `joining` and the
    /// candidate stays in the slot until a `finish_*`.
    pub fn take_request(
        &mut self,
        now_ms: u64,
        gate: &mut ScanGate,
        current_ssid: &[u8],
        current_psk: &Secret<63>,
    ) -> Option<Take> {
        if self.slot.state != SlotState::Pending {
            return None;
        }
        let n = self.slot.n;
        if !self.slot.psk_given {
            if self.slot.ssid.as_slice() != current_ssid {
                return Some(self.refuse(n, TakeState::NeedsPsk));
            }
            let _ = self.slot.psk.set(current_psk.expose());
        }
        if gate.admit_join(now_ms) == Admission::Busy {
            return Some(self.refuse(n, TakeState::Busy));
        }
        self.slot.state = SlotState::Running;
        self.history.record(self.age(n), TakeState::Taken);
        self.status = Some(JoinStatus {
            n,
            state: JoinState::Joining,
        });
        Some(Take::Run {
            n,
            via_station: self.slot.via_station,
        })
    }

    fn refuse(&mut self, n: u32, why: TakeState) -> Take {
        self.slot.psk.wipe();
        self.slot.state = SlotState::Refused(why);
        self.history.record(self.age(n), why);
        Take::Refused { n }
    }

    /// The running join's candidate network.
    pub fn candidate(&self) -> Option<(&[u8], &Secret<63>)> {
        (self.slot.state == SlotState::Running)
            .then_some((self.slot.ssid.as_slice(), &self.slot.psk))
    }

    /// The join succeeded: copy the candidate into the task's current credentials, in this order
    /// and in one step (so the glue cannot wipe it first, I8), then wipe the slot (I13) and
    /// publish `joined`.
    pub fn finish_joined(&mut self, current_ssid: &mut Ssid, current_psk: &mut Secret<63>) {
        if self.slot.state != SlotState::Running {
            return;
        }
        current_ssid.clear();
        let _ = current_ssid.extend_from_slice(&self.slot.ssid);
        let _ = current_psk.set(self.slot.psk.expose());
        self.end(Some(JoinState::Joined));
    }

    /// The join failed: wipe the candidate and publish `failed(reason)`.
    pub fn finish_failed(&mut self, reason: JoinReason) {
        self.end(Some(JoinState::Failed(reason)));
    }

    /// The store's verdict was lost: wipe the candidate, publish no outcome.
    pub fn finish_unknown(&mut self) {
        self.end(None);
    }

    fn end(&mut self, state: Option<JoinState>) {
        if self.slot.state != SlotState::Running {
            return;
        }
        if let Some(state) = state {
            self.status = Some(JoinStatus {
                n: self.slot.n,
                state,
            });
        }
        self.slot.clear();
    }
}
