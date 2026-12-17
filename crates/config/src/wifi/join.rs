//! The live Wi-Fi join (change `m1-setup-network`, design D5, tasks 2.1 and 2.3), sans-IO like
//! the policy and the scan gate beside it.
//!
//! - [`JoinMailbox`] is the hand-off between the HTTP handler and the `wifi` task: a depth-1
//!   numbered request slot that holds the candidate credentials (they never leave the heap slot,
//!   design D8 R7), the published join flag and the numbered outcome (`joining` then `joined` or
//!   `failed(reason)`).
//! - [`JoinDriver`] is steps 1 to 7 of D5 as a pure state machine. It returns a [`JoinStep`] for the
//!   glue to perform and is fed the result as an event, with the time injected; the glue owns the
//!   radio and the store. It never sees a password.
//!
//! The glue's contract, which the tests' model glue follows:
//! - perform the [`JoinStep`] returned; feed its result to the matching `JoinDriver::*` method, or,
//!   when [`JoinDriver::deadline_ms`] passes first, call [`JoinDriver::tick`] and drop the
//!   pending operation;
//! - [`JoinStep::Stage`] is one synchronous operation: reset the result slot and stage the Wi-Fi-only
//!   `SystemUpdate` with no `.await` between them (safety review 0.9 S3), so a completion of an
//!   earlier write can never be read as this join's verdict;
//! - on [`JoinStep::Finish`]: wipe the candidate ([`JoinMailbox::finish`]), release the gate
//!   ([`ScanGate::join_ended`](super::ScanGate::join_ended)), and act on the [`JoinEnd`].

use heapless::Vec;

use super::scan::SSID_BYTES;
use super::{Admission, ScanGate};
use crate::Secret;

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
        station_was_up: bool,
    },
    /// The store gave no verdict in time: publish no outcome, request the patient restart, and
    /// do not restore (the record decides after the restart, I8).
    RestartUnknown,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Idle,
    Grace { until: u64 },
    Disconnecting { until: u64 },
    SettingConfig,
    Connecting { until: u64 },
    Address { until: u64 },
    Staging { until: u64, retry_at: Option<u64> },
    Verdict { until: u64 },
}

/// The join sequence of D5 steps 1 to 7. At most a few words of state (R7).
#[derive(Clone, Copy, Debug)]
pub struct JoinDriver {
    phase: Phase,
    station_up: bool,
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
        }
    }

    pub fn is_running(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    /// JoinStep 1: the task took request `n` at `now_ms` and the gate admitted it. `station_up`: the
    /// station is connected now. Through the station the first radio step waits [`JOIN_GRACE_MS`].
    pub fn start(&mut self, now_ms: u64, via_station: bool, station_up: bool) -> JoinStep {
        self.station_up = station_up;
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

    fn set_candidate(&mut self) -> JoinStep {
        self.phase = Phase::SettingConfig;
        JoinStep::SetCandidate
    }

    /// The first moment [`JoinDriver::tick`] has something to do, `None` when only an event can
    /// move the sequence.
    pub fn deadline_ms(&self) -> Option<u64> {
        match self.phase {
            Phase::Idle | Phase::SettingConfig => None,
            Phase::Grace { until }
            | Phase::Disconnecting { until }
            | Phase::Connecting { until }
            | Phase::Address { until }
            | Phase::Verdict { until } => Some(until),
            Phase::Staging { until, retry_at } => Some(retry_at.map_or(until, |r| r.min(until))),
        }
    }

    /// Time reached `now_ms`: act on every deadline that passed. Idempotent before the deadline.
    pub fn tick(&mut self, now_ms: u64) -> JoinStep {
        match self.phase {
            Phase::Grace { until } if now_ms >= until => self.after_grace(now_ms),
            Phase::Disconnecting { until } if now_ms >= until => self.set_candidate(),
            Phase::Connecting { until } if now_ms >= until => self.fail(JoinReason::Failed),
            Phase::Address { until } if now_ms >= until => self.fail(JoinReason::NoAddress),
            Phase::Staging { until, retry_at } => {
                if now_ms >= until {
                    self.fail(JoinReason::NotSaved)
                } else if retry_at.is_some_and(|r| now_ms >= r) {
                    self.phase = Phase::Staging {
                        until,
                        retry_at: None,
                    };
                    JoinStep::Stage {
                        lock_window_ms: until - now_ms,
                    }
                } else {
                    JoinStep::Wait
                }
            }
            Phase::Verdict { until } if now_ms >= until => {
                self.phase = Phase::Idle;
                JoinStep::Finish(JoinEnd::RestartUnknown)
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

    /// JoinStep 2: the radio took the candidate configuration (`ok`), or refused it.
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

    /// JoinStep 3: the station associated.
    pub fn connected(&mut self, now_ms: u64) -> JoinStep {
        match self.phase {
            // A result at or after the bound is a timeout: the bound wins a tie.
            Phase::Connecting { until } if now_ms < until => {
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

    /// JoinStep 3: the connection attempt failed.
    pub fn connect_failed(&mut self, now_ms: u64, why: ConnectFailure) -> JoinStep {
        match self.phase {
            Phase::Connecting { until } if now_ms < until => self.fail(why.reason()),
            Phase::Connecting { .. } => self.tick(now_ms),
            _ => JoinStep::Wait,
        }
    }

    /// JoinStep 4: the station has an IPv4 address. Only now is the store tried (I7).
    pub fn address_found(&mut self, now_ms: u64) -> JoinStep {
        match self.phase {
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

    /// JoinStep 5: the result of one [`JoinStep::Stage`]. A write that was staged is awaited whatever the
    /// time: it will end, so it is never reported as not saved.
    pub fn stage_tried(&mut self, now_ms: u64, result: StageTry) -> JoinStep {
        let Phase::Staging { until, .. } = self.phase else {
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

    /// JoinStep 5: the store's verdict. `written`: the record was written. A verdict at or after the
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

    /// JoinStep 7. Reached only before a write was staged, or after the store refused it: the stored
    /// record is the previous one (I8).
    fn fail(&mut self, reason: JoinReason) -> JoinStep {
        self.phase = Phase::Idle;
        JoinStep::Finish(JoinEnd::Failed {
            reason,
            station_was_up: self.station_up,
        })
    }
}

type Ssid = Vec<u8, SSID_BYTES>;

/// The candidate password of a take (I17, safety review 0.9 S2): an absent password is the
/// task's own current one, and only for the SSID it belongs to; for any other SSID there is no
/// password and the request is refused. Checked where the password is used, so a join that
/// completed after the handler's early check cannot hand the old password to another network.
pub fn resolve_psk(
    requested_ssid: &[u8],
    given: Option<Secret<63>>,
    current_ssid: &[u8],
    current_psk: &Secret<63>,
) -> Option<Secret<63>> {
    match given {
        Some(psk) => Some(psk),
        None if requested_ssid == current_ssid => Some(current_psk.clone()),
        None => None,
    }
}

#[derive(Debug)]
enum Slot {
    Free,
    Pending {
        n: u32,
        via_station: bool,
        ssid: Ssid,
        psk: Option<Secret<63>>,
    },
    /// The take was refused; the handler reads why and releases.
    Refused {
        n: u32,
        why: TakeState,
    },
    Running {
        n: u32,
        ssid: Ssid,
        psk: Secret<63>,
    },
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
    /// The request is not (or no longer) this handler's.
    Gone,
}

/// What the task took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    Run { n: u32, via_station: bool },
    Refused { n: u32 },
}

/// The hand-off between handlers (core 0, many) and the `wifi` task. Plain data: the firmware
/// boxes it on the heap at boot behind a critical-section mutex, so every method is one short,
/// await-free step. One request is outstanding at a time.
#[derive(Debug)]
pub struct JoinMailbox {
    /// Published by the task: a join would be admitted ([`ScanGate::join_idle`]).
    idle: bool,
    slot: Slot,
    next: u32,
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
            slot: Slot::Free,
            next: 0,
            status: None,
        }
    }

    /// A mailbox whose counter starts at `first` (tests of the counter's wrap).
    pub const fn starting_at(first: u32) -> Self {
        let mut mailbox = Self::new();
        mailbox.next = first;
        mailbox
    }

    // Handler side.

    /// Send a request: `None` (503 `busy`) at once when the task has not published `idle` or the
    /// slot is in use, or when the SSID exceeds 32 bytes (the caller validated it already).
    /// `psk: None` keeps the current password, accepted by the task only for the current SSID.
    pub fn submit(
        &mut self,
        via_station: bool,
        ssid: &[u8],
        psk: Option<Secret<63>>,
    ) -> Option<u32> {
        if !self.idle || !matches!(self.slot, Slot::Free) {
            return None;
        }
        let ssid = Ssid::from_slice(ssid).ok()?;
        let n = self.next;
        self.next = self.next.wrapping_add(1);
        self.slot = Slot::Pending {
            n,
            via_station,
            ssid,
            psk,
        };
        Some(n)
    }

    /// The state of request `n` as the handler sees it.
    pub fn take_state(&self, n: u32) -> TakeState {
        match &self.slot {
            Slot::Pending { n: m, .. } if *m == n => TakeState::Waiting,
            Slot::Running { n: m, .. } if *m == n => TakeState::Taken,
            Slot::Refused { n: m, why } if *m == n => *why,
            _ => TakeState::Gone,
        }
    }

    /// The handler gives up waiting for the take (its 2 s, or it was dropped): `true` when the
    /// request was withdrawn before the task took it (503 `busy`, nothing runs), `false` when it
    /// was taken (202, the join runs). A refusal it did not read is released.
    pub fn withdraw(&mut self, n: u32) -> bool {
        match &mut self.slot {
            Slot::Pending { n: m, psk, .. } if *m == n => {
                if let Some(psk) = psk {
                    psk.wipe();
                }
                self.slot = Slot::Free;
                true
            }
            Slot::Refused { n: m, .. } if *m == n => {
                self.slot = Slot::Free;
                true
            }
            _ => false,
        }
    }

    /// The handler read a refusal: free the slot. Ignored for another number.
    pub fn release(&mut self, n: u32) {
        if matches!(self.slot, Slot::Refused { n: m, .. } if m == n) {
            self.slot = Slot::Free;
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
    /// task's current one is refused (I17); one the gate does not admit is refused `busy`.
    /// Otherwise the join is `joining` and the candidate stays in the slot until
    /// [`JoinMailbox::finish`].
    pub fn take_request(
        &mut self,
        now_ms: u64,
        gate: &mut ScanGate,
        current_ssid: &[u8],
        current_psk: &Secret<63>,
    ) -> Option<Take> {
        let Slot::Pending {
            n,
            via_station,
            ssid,
            psk,
        } = core::mem::replace(&mut self.slot, Slot::Free)
        else {
            return None;
        };
        let Some(psk) = resolve_psk(&ssid, psk, current_ssid, current_psk) else {
            self.slot = Slot::Refused {
                n,
                why: TakeState::NeedsPsk,
            };
            return Some(Take::Refused { n });
        };
        if gate.admit_join(now_ms) == Admission::Busy {
            let mut psk = psk;
            psk.wipe();
            self.slot = Slot::Refused {
                n,
                why: TakeState::Busy,
            };
            return Some(Take::Refused { n });
        }
        self.slot = Slot::Running { n, ssid, psk };
        self.status = Some(JoinStatus {
            n,
            state: JoinState::Joining,
        });
        Some(Take::Run { n, via_station })
    }

    /// The running join's candidate network.
    pub fn candidate(&self) -> Option<(&[u8], &Secret<63>)> {
        match &self.slot {
            Slot::Running { ssid, psk, .. } => Some((ssid, psk)),
            _ => None,
        }
    }

    /// The join ended: wipe the candidate password in place (I13) and publish `state`, or
    /// nothing for [`JoinEnd::RestartUnknown`] (`None`).
    pub fn finish(&mut self, state: Option<JoinState>) {
        if let Slot::Running { n, psk, .. } = &mut self.slot {
            psk.wipe();
            if let Some(state) = state {
                self.status = Some(JoinStatus { n: *n, state });
            }
            self.slot = Slot::Free;
        }
    }

    /// The published state for an end.
    pub fn state_of(end: JoinEnd) -> Option<JoinState> {
        match end {
            JoinEnd::Joined => Some(JoinState::Joined),
            JoinEnd::Failed { reason, .. } => Some(JoinState::Failed(reason)),
            JoinEnd::RestartUnknown => None,
        }
    }
}
