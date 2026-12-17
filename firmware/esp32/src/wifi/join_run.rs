//! The Wi-Fi join sequence in the `wifi` task (change `m1-setup-network`, design D5 steps 1 to 7,
//! task 3.4): the glue of `config::wifi::JoinDriver`, following the contract in its module doc.
//! The driver decides and bounds every step; this file performs them on the radio, the station
//! stack and the store, and feeds the results back with the time.
//!
//! - Waits run to the driver's deadline (`deadline_ms`), then `tick`; an operation that has not
//!   ended by then is dropped (`with_deadline`).
//! - `SetCandidate` is synchronous: the candidate's `StationConfig` is built from the slot inside
//!   the mailbox's critical section (`with_candidate`), then `set_config` is called outside it on
//!   that stack copy, and `config_set` is fed, all before any `.await`. The candidate never leaves
//!   the heap slot across an `.await` (design D8 R7); the stack copy is not wiped (I13 known gap).
//! - `Stage` takes the PUT lock (at most the window), then resets the system verdict and stages in
//!   one synchronous call (S3); the lock is kept across a manager `Busy` retry and through
//!   `AwaitVerdict`, so no system PUT can stage or reset the verdict meanwhile, and released once
//!   the verdict came or was given up.
//! - A `connect_async` cut at its bound leaves the driver's attempt running: the finish of a failed
//!   join always disconnects (a disconnect also cancels an attempt in progress), bounded by 2 s.
//! - The address: embassy-net drops the station's lease and restarts DHCP only when its runner sees
//!   the link go down, so the disconnect step also waits, within its 2 s, for the stack to report
//!   the link down (`Stack::is_link_up`, the runner's own view, updated in the same poll that drops
//!   the lease), and only that is reported as `address_cleared` (I7, safety review M1 and group 3
//!   code review). The address step accepts one only while the station is connected.
//!
//! Finish, in the contract's order: the mailbox first (`finish_joined` copies the candidate into
//! the task's credentials, then wipes it; the others wipe it), then the gate and the policy, then
//! the radio (`Failed`: disconnect, the previous network restored, never the candidate).
//! `RestartUnknown` publishes nothing, restores nothing, keeps the gate `Joining` and requests the
//! patient restart (`restart::request_unattended`, design D6, S1); the task then parks.
//!
//! The password is never logged: only the join's number, the step and error kinds.
//!
//! Cancellation: this future runs inside the task and is never dropped before its end (the
//! `select` it runs in ends only with it). Reboot: nothing here survives one; the stored record
//! (old or new in full, F15) decides the network after it.

use core::sync::atomic::Ordering;

use config::wifi::{
    ConnectFailure, JOIN_DISCONNECT_MS, JoinDriver, JoinEnd, JoinStep, ScanGate, StageTry,
    WifiPolicy,
};
use embassy_net::Stack;
use embassy_time::{Duration, Instant, Timer, with_deadline, with_timeout};
use esp_radio::wifi::{ConnectionError, DisconnectReason, WifiController};
use log::{info, warn};

use super::{Credentials, STATION_JOINED, now_ms, set_radio, station_config};
use crate::installer_path::{self, PutGuard};
use crate::{join, restart};

/// The station's address is polled this often (D5 step 4).
const ADDRESS_POLL: Duration = Duration::from_millis(250);
const DISCONNECT_BOUND: Duration = Duration::from_millis(JOIN_DISCONNECT_MS);

/// What a join borrows from the task.
pub(super) struct Join<'a> {
    pub controller: &'a mut WifiController<'static>,
    pub policy: &'a mut WifiPolicy,
    pub gate: &'a mut ScanGate,
    pub creds: &'a mut Credentials,
    pub port: join::Port,
    pub sta: Option<Stack<'static>>,
}

impl Join<'_> {
    /// Run join `n`, which the task took, to its end. True when the unit restarts with no outcome
    /// (the store's verdict was lost): the task must then leave the radio, the gate and the
    /// policy alone.
    pub async fn run(self, n: u32, via_station: bool) -> bool {
        let Join {
            controller,
            policy,
            gate,
            creds,
            port,
            sta,
        } = self;
        info!(
            "wifi: join {} started{}",
            n,
            if via_station {
                " through the station"
            } else {
                ""
            }
        );
        let mut driver = JoinDriver::new();
        let mut put_lock: Option<PutGuard> = None;
        let mut step = driver.start(now_ms(), via_station, policy.station_up());
        let end = loop {
            step = match step {
                JoinStep::Finish(end) => break end,
                JoinStep::Wait => match driver.deadline_ms() {
                    Some(at) => {
                        Timer::at(Instant::from_millis(at)).await;
                        driver.tick(now_ms())
                    }
                    // Not reachable: the driver waits only for a deadline. Ending as a failure
                    // restores the previous network rather than hanging the task.
                    None => {
                        break JoinEnd::Failed {
                            reason: config::wifi::JoinReason::Failed,
                            station_was_up: policy.station_up(),
                            associated: true,
                        };
                    }
                },
                JoinStep::Disconnect => {
                    let gone = with_deadline(bound(&driver), async {
                        let _ = controller.disconnect_async().await;
                        link_down(sta).await;
                    })
                    .await;
                    // Unless the runner saw the link down, a lease (now, or one renewed later)
                    // may be the previous network's: the driver then fails the join (I7, M1).
                    if link_seen_down(sta) {
                        driver.address_cleared();
                    }
                    match gone {
                        Ok(()) => driver.disconnected(now_ms()),
                        Err(_) => driver.tick(now_ms()),
                    }
                }
                JoinStep::SetCandidate => {
                    if link_seen_down(sta) {
                        driver.address_cleared();
                    }
                    let ok = set_candidate(controller, policy, creds, port);
                    driver.config_set(now_ms(), ok)
                }
                JoinStep::Connect { .. } => {
                    match with_deadline(bound(&driver), controller.connect_async()).await {
                        Ok(Ok(_)) => driver.connected(now_ms()),
                        Ok(Err(e)) => driver.connect_failed(now_ms(), failure(n, &e)),
                        // The outcome line says `Failed`; the attempt is cancelled at the finish.
                        Err(_) => driver.tick(now_ms()),
                    }
                }
                JoinStep::AwaitAddress { .. } => {
                    // The driver takes an address only once it was told the runner saw the link
                    // down since the disconnect; otherwise it answers `AwaitAddress` again.
                    let found = with_deadline(bound(&driver), async {
                        loop {
                            if link_seen_down(sta) {
                                driver.address_cleared();
                            } else if controller.is_connected() && address(sta) {
                                let step = driver.address_found(now_ms());
                                if !matches!(step, JoinStep::AwaitAddress { .. }) {
                                    break step;
                                }
                            }
                            Timer::after(ADDRESS_POLL).await;
                        }
                    })
                    .await;
                    match found {
                        Ok(step) => step,
                        Err(_) => driver.tick(now_ms()),
                    }
                }
                JoinStep::Stage { lock_window_ms } => {
                    // Kept across a manager `Busy` retry, so no system PUT stages in the gap.
                    if put_lock.is_none() {
                        put_lock = installer_path::lock_for_join(lock_window_ms).await;
                    }
                    let tried = match &put_lock {
                        Some(held) => timed_stage(|| {
                            port.with_candidate(|ssid, psk| {
                                installer_path::stage_join(held, ssid, psk)
                            })
                            .unwrap_or(StageTry::Refused)
                        }),
                        None => StageTry::LockTimeout,
                    };
                    if !matches!(tried, StageTry::Staged | StageTry::Busy) {
                        put_lock = None;
                    }
                    driver.stage_tried(now_ms(), tried)
                }
                JoinStep::AwaitVerdict { .. } => {
                    let verdict =
                        with_deadline(bound(&driver), crate::config_task::SYSTEM_RESULT.wait())
                            .await;
                    put_lock = None;
                    match verdict {
                        Ok(result) => driver.verdict(now_ms(), result.is_ok()),
                        Err(_) => driver.tick(now_ms()),
                    }
                }
            };
        };
        drop(put_lock);
        match end {
            JoinEnd::Joined => {
                port.finish_joined(&mut creds.ssid, &mut creds.psk);
                gate.join_ended();
                STATION_JOINED.store(true, Ordering::Relaxed);
                policy.join_succeeded(now_ms());
                info!("wifi: join {} joined and stored", n);
                false
            }
            JoinEnd::Failed {
                reason,
                station_was_up,
                ..
            } => {
                port.finish_failed(reason);
                gate.join_ended();
                policy.join_failed(now_ms(), station_was_up);
                info!("wifi: join {} failed: {:?}", n, reason);
                // When in doubt, disconnect: it also cancels an attempt cut at its bound.
                let _ = with_timeout(DISCONNECT_BOUND, controller.disconnect_async()).await;
                // The previous network, never the candidate (I8): the policy reconnects it.
                if let Err(e) = super::apply_radio(controller, policy.radio(), creds) {
                    warn!("wifi: join {}: restore refused: {:?}", n, e);
                    policy.radio_unapplied();
                }
                false
            }
            JoinEnd::RestartUnknown(token) => {
                port.finish_unknown();
                port.publish_idle(false);
                warn!(
                    "wifi: join {}: no verdict from the store, restarting (the record decides)",
                    n
                );
                restart::request_unattended(token);
                true
            }
        }
    }
}

/// The driver's current deadline as an instant (every phase that awaits has one).
fn bound(driver: &JoinDriver) -> Instant {
    driver
        .deadline_ms()
        .map_or(Instant::from_millis(now_ms()), Instant::from_millis)
}

/// `set_config` with the candidate as the station, in the current mode. Synchronous: the
/// candidate's configuration exists only for this call.
#[inline(never)]
fn set_candidate(
    controller: &mut WifiController<'static>,
    policy: &WifiPolicy,
    creds: &Credentials,
    port: join::Port,
) -> bool {
    let Some(Some(station)) = port.with_candidate(station_config) else {
        return false;
    };
    set_radio(controller, policy.radio(), Some(station), creds).is_ok()
}

/// F11: the driver's reason for a failed attempt (verified L2 and L3), logged as the driver gave it
/// (the reason only: the error also carries the network's SSID and BSSID).
fn failure(n: u32, e: &ConnectionError) -> ConnectFailure {
    let ConnectionError::Failed(info) = e else {
        return ConnectFailure::Other;
    };
    info!("wifi: join {}: connect failed: {:?}", n, info.reason);
    match info.reason {
        DisconnectReason::NoAccessPointFound => ConnectFailure::NoAccessPointFound,
        DisconnectReason::AuthenticationFailed => ConnectFailure::AuthenticationFailed,
        DisconnectReason::HandshakeTimeout => ConnectFailure::HandshakeTimeout,
        DisconnectReason::FourWayHandshakeTimeout => ConnectFailure::FourWayHandshakeTimeout,
        _ => ConnectFailure::Other,
    }
}

/// The staging runs with core-0 interrupts off (the mailbox's critical section around the CONFIG
/// lock, design D8); test images report its longest run in `/debug/stats` `join.stage_worst_us`.
#[inline(always)]
fn timed_stage(stage: impl FnOnce() -> StageTry) -> StageTry {
    #[cfg(feature = "test-hooks")]
    let started = Instant::now();
    let tried = stage();
    #[cfg(feature = "test-hooks")]
    crate::hooks::note_join_stage(started.elapsed().as_micros());
    tried
}

/// The station stack has an IPv4 address.
fn address(sta: Option<Stack<'static>>) -> bool {
    sta.and_then(crate::net::station_address).is_some()
}

/// The station stack's runner saw the link down, so it dropped any lease (true without a stack).
fn link_seen_down(sta: Option<Stack<'static>>) -> bool {
    sta.is_none_or(|s| !s.is_link_up())
}

/// Resolves once the station stack's runner saw the link down (at once without a stack).
async fn link_down(sta: Option<Stack<'static>>) {
    if let Some(s) = sta {
        s.wait_link_down().await;
    }
}
