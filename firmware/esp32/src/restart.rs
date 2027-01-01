//! The restart service (change `m1-firmware-integration`, design D5 "Restart"; task 2.4 for the
//! request after a completed factory reset; task 5.7 for the `reset::restart` token, requested
//! once its 202 is written (`reset_path.rs`), and for the hold below; task 6.2 for the L2
//! scenarios, whose oracle is the `settled` line saying what the restart waited for).
//!
//! On a request it notes `t_req`, asks core 1 for a publish now (`PUBLISH_REQ`, `CORE1_WAKE`),
//! then waits, at most `api::reset::RESTART_WAIT_MS` (10 s; 60 s for an unattended restart,
//! below) in total, until (1) the `config` task has taken a snapshot read at or after `t_req`
//! (`CONFIG_OBSERVED_AT`), (2) no configuration `Op` and no step of the session history or
//! of the broker certificate is in flight, and no language is being added or removed
//! (`Slots::language_runs`: a download is given up within moments, the last calls of one being
//! stored are made), and (3) no user write is due
//! (`api::reset::restart_waits_for_user_write`, which first gives the manager the settings, the
//! session limit and the start of the latest publish), then resets.
//! Once (1) and (4) below are clear, with writable storage and while 5 s of the bound are left, every
//! unsaved user setting is due at once (`api::reset::restart_allows_user_write`, change
//! `m4-restart-saves-settings`): a new current or schedule does not wait for its 30 s.
//! Why: a mode Off answered 200 must reach flash first, or the stored Normal would resume after
//! the dwell.
//! Past the bound it resets anyway, as a power cut would (`settings_not_saved` was shown).
//!
//! A fourth condition: (4) every command core 1 applied is in a published snapshot
//! (`Slots::runs_published`; if not, a publish is asked for). A handler at its deadline may
//! answer before that publish (`command_path.rs`), so (3) alone could read an older snapshot.
//!
//! The conditions are checked again after the log flush, with the holds below and with no
//! `.await` between that check and the reset (`api::reset::after_log_flush`); any of them not met
//! sends the restart back to waiting, within the same bound (nightly 2026-12-16: an Off
//! run during the flush had its store cut). This covers every command answered 200 before the
//! reset: handlers write on this core's executor, so once the last check runs no further answer
//! is written; every command already answered (or being answered) was applied before the check,
//! so by (4) it is in the latest snapshot, which the check feeds to the manager itself rather
//! than wait for the `config` task's turn. A command core 1 runs after the check is applied to
//! the controller but never answered, as on a power cut.
//!
//! A fifth condition (change `m2-phases-energy-meter`, design D5; task 5.2): (5) the meter flush
//! (`api::reset::EnergyFlush`). At the first check with (2) and (4) clear, no user write pending
//! (a due one included), at least `RESTART_WRITE_MIN_LEFT_MS` (5 s) of the bound left
//! (change `m4-restart-waits` D2) and storage not read-only, the restart calls `flush_energy(t_req)`
//! once; if it accepts (image marked, no factory reset, something to save), the restart also waits
//! until one meter store attempt that started at or after `t_req` has ended, stored or not, or
//! nothing is left to save, and never while a factory reset runs (it drops the flush). A gate
//! that fails first skips (5) for this restart. `next_op` order keeps an Off ahead of the meter store.
//! The bound is unchanged, so an unattended restart waits for that one attempt at most.
//!
//! A sixth condition (change `m4-session-history`, design D4): (6) no session of the history is to
//! be written now (`api::reset::EnergyFlush::history_holds`, at every check, right after (5) and
//! under the same lock). It is also what lets the manager start a row once a restart is asked: one
//! flash call, after the meter flush, while at least 5 s of the bound are left. A session that
//! cannot be written in that time is not waited for and is lost, as in a power cut.
//!
//! A seventh condition (change `m3-http-inputs`, D2): (7) no change of the input token is queued or
//! being stored (`api::reset::restart_waits_for_input_token`). (2) covers the store only: a
//! revocation cut while it is queued would leave the token stored, and its client without an answer.
//!
//! Hold during a factory reset (safety review of 2.4, task 6.2 carry-over, done by 5.7): while a
//! reset pauses the charger (latch `Pausing`, bounded by the PIN check plus 11 s: a restart
//! accepted before the latch was not refused), or while an accepted reset is being answered or
//! erased (latch `EraseAccepted` or `Erasing`) and the manager has neither completed it nor
//! reported it stalled, the restart waits, and the bound starts again from the end of that
//! hold. The hold is checked again after the log flush, with no `.await` between that check and
//! the reset, so a reset that moved on during the flush is not cut either. So a restart accepted mid-reset never cuts the erase
//! sequence (it lands once `reset_complete()`, like the reset's own request), and a reset that
//! stalls (a step failed 3 times, `reset_stalled`) can still be left by a restart, which
//! `m1-api-v1` D3 keeps as the way out (every prefix of the erase is safe, `m1-config` D8). The hold
//! is bounded by the erase itself: each step succeeds or, after 3 failures 1000 ms apart, stalls;
//! and, for a `config` task wedged in an `.await` (which the watchdog does not see: both cores keep
//! running), by [`api::reset::RESTART_HOLD_MAX_MS`] from the first moment it held the restart
//! (safety review of 6.1/6.2): past it the reset is cut with a warning, which every prefix of the
//! erase allows, and the bound is no longer pushed forward.
//!
//! Hold during the image mark (task 10.1, global safety review): while `validity` rewrites the
//! selected `otadata` entry (`OTADATA_REWRITE`, from just before its erase through its read-back),
//! the restart waits the same way, checked before the bound and again after the log flush.
//! A reset between the erase and the write would leave the entry blank and the bootloader would
//! boot by the other one. Without this hold the observation condition does not cover it: the mark
//! can start in the very `config` turn that made the observation the restart waited for. Bounded
//! by the mark's flash operations, so no cap: at most four (a failed write is retried), each bounded
//! by the spacing, the core-1 turn wait and the operation itself.
//!
//! Unattended restarts (change `m1-setup-network`, design D6, safety review 0.9 S1, task 3.7):
//! [`request_unattended`] is for the restarts no user asked for (the timed one after a setup join,
//! the one after a join whose store verdict was lost). It waits for the same conditions, checked
//! every 1 s, and is cut only after 60 s (`api::reset::RestartKind::Unattended`), far above the
//! 5000 ms of a degraded Off store, so a user's Off sent just before it is stored first (I18). The
//! kind is read once, when the task wakes: an unattended request made before then makes the whole
//! wait patient (never less safe); a request made after it changes nothing, as before.
//!
//! Patient once switched (change `m2-ota-not-while-charging`, design D7, A30, I12): once
//! `SLOTS.is_switched()` the restart waits as `RestartKind::Unattended` whoever asked for it (the
//! switch's own request, an installer restart after it), because an update held under the relaxed
//! heap reserve may have an Off store behind it. Checked at the task's wake and at each check
//! (`SettleWait::patient_once_switched`), through its own test of `Slots`, not through
//! `config::wifi::UnattendedRestart`.
//!
//! Hold while the controller restarts (change `m3-controller-installer-tools`, D13): while an
//! installer command `RestartController` has not ended, the restart waits, as for the image mark,
//! so that Nova is there while the controller starts at its own maximum. The restarts that a client
//! asks for are refused then (503 `busy`), so this holds an unattended one. [`request`] tells the
//! command slot that Nova restarts, so no installer command starts after it, and the hold ends
//! with the command that was in the link, 23 s after its request at most.
//!
//! The badge reader (change `m4-reader-bus-guard`): its bus is kept quiet from the end of the log
//! flush to the reset, so the reset cuts no transfer. That wait is bounded (`reader_bus::quiet`).
//!
//! No part in the hand-over note: the control loop keeps it up to date, whatever ends this run
//! (`handover_note`, change `m2-pause-across-restart` D3).
//!
//! Core 0 only. Cancellation: none, the reset ends everything. Reboot: the request is not kept.

use core::sync::atomic::{AtomicBool, Ordering};

use api::queue::Latch;
use api::reset::{
    AfterFlush, EnergyFlush, FlushInputs, RESTART_HOLD_MAX_MS, RestartKind, SettleCheck,
    SettleWait, after_log_flush, restart_allows_user_write, restart_hold_expired, restart_kind,
    restart_waits_for_input_token, restart_waits_for_reset, restart_waits_for_user_write,
};
use config::ConfigManager;
use config::wifi::UnattendedRestart;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer};
use log::{info, warn};

use crate::config_task::{CONFIG_WAKE, OP_IN_FLIGHT, with_config};
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::shared::{CONFIG_OBSERVED_AT, CORE1_WAKE, PUBLISH_REQ, SLOTS, published_user};
use crate::validity::OTADATA_REWRITE;

/// Time for the console drain to print the last line before the reset.
const LOG_FLUSH: Duration = Duration::from_millis(50);

static RESTART: Signal<CS, ()> = Signal::new();
/// A restart was requested, of either kind (the `wifi` task drops its timed one then).
static REQUESTED: AtomicBool = AtomicBool::new(false);
/// An unattended restart was requested (module doc).
static UNATTENDED: AtomicBool = AtomicBool::new(false);

/// Ask for a restart (once is enough; later requests change nothing).
pub fn request() {
    SLOTS.nova_restarts();
    REQUESTED.store(true, Ordering::Release);
    crate::mqtt::restart_requested();
    RESTART.signal(());
}

/// Ask for a restart that no user asked for (module doc): the token comes from the Wi-Fi policy
/// or the join sequence (`config::wifi::UnattendedRestart`).
pub fn request_unattended(_why: UnattendedRestart) {
    UNATTENDED.store(true, Ordering::Release);
    request();
}

/// A restart was requested in this boot.
pub fn requested() -> bool {
    REQUESTED.load(Ordering::Acquire)
}

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// `CONFIG_OBSERVED_AT` holds the low 32 bits of a snapshot's `read_at_ms`: compared with
/// wrapping arithmetic, valid while the two are less than 24 days apart.
fn observed_since(t_req_ms: u64) -> bool {
    let observed = CONFIG_OBSERVED_AT.load(Ordering::Acquire);
    (observed.wrapping_sub(t_req_ms as u32) as i32) >= 0
}

/// A factory reset that a restart must not cut (module doc, `api::reset::restart_waits_for_reset`):
/// one pausing the charger, or one whose 202 is being written or whose erase is ordered or running
/// (the latch stays there until the restart, and covers the moment between the order and the
/// `config` task's `factory_reset`) that the manager has neither completed nor reported stalled.
fn reset_holds() -> bool {
    let latch = SLOTS.latch();
    if latch == Latch::Open {
        return false;
    }
    let (complete, stalled) =
        with_config(|c| (c.reset_complete(), c.warnings().reset_stalled)).unwrap_or((false, false));
    restart_waits_for_reset(latch, complete, stalled)
}

/// The factory reset's hold on the restart, capped at [`RESTART_HOLD_MAX_MS`] from its first
/// moment (module doc). Kept across the log flush, so a hold that comes back there counts on.
#[derive(Default)]
struct Hold {
    since_ms: Option<u64>,
    expired: bool,
    /// The image mark's hold was logged (once per restart).
    mark_logged: bool,
    /// The same for the restart of the controller.
    controller_logged: bool,
}

impl Hold {
    /// Whether the restart waits for the image mark now (module doc).
    fn mark_holds(&mut self) -> bool {
        if !OTADATA_REWRITE.load(Ordering::Acquire) {
            return false;
        }
        if !self.mark_logged {
            self.mark_logged = true;
            info!("restart: held while the image mark rewrites otadata");
        }
        true
    }

    /// Whether the restart waits for the start of the controller now (module doc).
    fn controller_holds(&mut self) -> bool {
        if !SLOTS.controller_restarting() {
            return false;
        }
        if !self.controller_logged {
            self.controller_logged = true;
            info!("restart: held while the controller restarts");
        }
        true
    }

    /// Whether the restart still waits for a factory reset now.
    fn holds(&mut self, now: u64) -> bool {
        if self.expired || !reset_holds() {
            return false;
        }
        let since = *self.since_ms.get_or_insert_with(|| {
            info!("restart: held while the factory reset runs");
            now
        });
        if restart_hold_expired(since, now) {
            self.expired = true;
            warn!(
                "restart: held {} ms by the factory reset, restarting without waiting for it",
                RESTART_HOLD_MAX_MS
            );
            return false;
        }
        true
    }
}

/// What the restart waited for, among the seven conditions of the module doc; logged when it
/// restarts (the L2 oracle of the scenarios that need a store or a write in its way, task 6.2).
#[derive(Clone, Copy, Default)]
struct Waited {
    observation: bool,
    store: bool,
    user_write: bool,
    publish: bool,
    energy: bool,
    history: bool,
    verifier: bool,
    /// Condition (5) of this restart, kept across the log flush.
    flush: EnergyFlush,
}

impl Waited {
    /// Checks the seven conditions (the factory reset hold is checked before them), notes those
    /// that held the restart, and says whether they are all met. `remaining_ms`: the time left in
    /// the bound at `now`. No `.await`: the last check runs right before the reset.
    fn settled(&mut self, t_req_ms: u64, now: u64, remaining_ms: u64) -> bool {
        // Read before the snapshot below, so that snapshot holds every run counted here.
        let publish = !SLOTS.runs_published();
        if publish {
            PUBLISH_REQ.store(true, Ordering::Release);
            CORE1_WAKE.signal(());
        }
        let observation = !observed_since(t_req_ms);
        let op = OP_IN_FLIGHT.load(Ordering::Acquire);
        // The whole job of a language, not each of its flash calls: nothing is in flight between two.
        // A download that may still be given up ends by itself.
        let store = op || SLOTS.language_runs();
        // The snapshot is read under the manager's lock, so nothing observes between the read
        // and this observation (module doc).
        let inputs = FlushInputs {
            remaining_ms,
            read_only: crate::storage::read_only(),
            // Decided only once (4) and (2) are clear: an Off that only an unpublished snapshot
            // holds is observed, and goes first, before the meter store is made due.
            // Not the language: the meter store goes before its next call, and is not lost with it.
            others_clear: !publish && !op,
        };
        let flush = &mut self.flush;
        let (user_write, energy, history, verifier) = with_config(|c| {
            // With the `now` of `remaining_ms`, as for the history below.
            let ready = !observation && !publish && !inputs.read_only;
            restart_allows_user_write(c, now, remaining_ms, ready);
            let user_write = user_write_due(c);
            // After the settings above, so a write they made pending defers the flush.
            let energy = flush.holds(c, t_req_ms, inputs);
            // After the flush, with the `now` of `remaining_ms`: a later one would push the last
            // start of a row past its last moment.
            let history = flush.history_holds(c, t_req_ms, now, remaining_ms);
            let verifier = restart_waits_for_input_token(c);
            (user_write, energy, history, verifier)
        })
        .unwrap_or((false, false, false, false));
        if energy || history || verifier {
            // The meter store, a row or the token's store is due: a turn now runs it.
            CONFIG_WAKE.signal(());
        }
        if user_write {
            // The `config` task may not have seen the snapshot yet: a turn now stores the write.
            CONFIG_WAKE.signal(());
        }
        self.observation |= observation;
        self.store |= store;
        self.user_write |= user_write;
        self.publish |= publish;
        self.energy |= energy;
        self.history |= history;
        self.verifier |= verifier;
        !(observation || store || user_write || publish || energy || history || verifier)
    }

    /// Conditions (5) to (7). The text up to "history" is an L2 oracle.
    fn log_flush(&self) {
        info!(
            "restart: energy flush {:?} (waited for it {}), history (waited for it {}), input token (waited for it {})",
            self.flush, self.energy, self.history, self.verifier
        );
    }
}

/// Whether a change of the user is still to be stored. Called under the manager's lock, so that the
/// latest published state is observed in the same step as it is read.
fn user_write_due(c: &mut ConfigManager) -> bool {
    let latest = published_user();
    if latest.is_some_and(|(_, user)| user.settings_asked) {
        c.user_settings_asked();
    }
    let latest = latest
        .as_ref()
        .map(|(s, user)| (&s.state.settings, user.session_limit, user.start_given));
    restart_waits_for_user_write(c, latest, now_ms())
}

/// What a download waits for before it opens a connection (`m6-github-update` D4b), and a handshake
/// before it computes: a command is under way, 1050 ms at most, and may ask for a store; a change of the
/// user is due, for which the `config` task is woken; or something is being stored. Never inlined: the
/// published state is copied here, not on the stack of a handshake.
#[inline(never)]
pub fn user_write_waits() -> bool {
    // First: a command gives its slot back once its change is in the published state read below.
    let commanded = SLOTS.free_count() < api::queue::SLOTS;
    let due = with_config(user_write_due).unwrap_or(false);
    if due {
        CONFIG_WAKE.signal(());
    }
    commanded || due || OP_IN_FLIGHT.load(Ordering::Acquire)
}

/// Whether a factory reset, the image mark or a restart of the controller holds the restart now
/// (module doc).
fn held(hold: &mut Hold, now: u64) -> bool {
    hold.mark_holds() || hold.controller_holds() || hold.holds(now)
}

/// The wait turns patient once the update has switched (module doc), logged once.
fn become_patient(wait: &mut SettleWait) {
    let before = wait.kind();
    wait.patient_once_switched(SLOTS.is_switched());
    if before != wait.kind() {
        info!("restart: update switched, waiting up to 60 s for pending writes");
    }
}

/// Waits until nothing holds the restart ([`held`]) and the configuration
/// settled (true), or the bound of `wait` (`api::reset::SettleWait`, kept across the log flush)
/// passed (false).
async fn wait_for_settings(
    wait: &mut SettleWait,
    t_req: u64,
    hold: &mut Hold,
    waited: &mut Waited,
) -> bool {
    loop {
        let now = now_ms();
        let held = held(hold, now);
        become_patient(wait);
        let remaining = wait.remaining_ms(now);
        match wait.check(now, held, || waited.settled(t_req, now, remaining)) {
            SettleCheck::Settled => {
                // Its own line: the L2 oracles parse the `settled` line below as it is.
                waited.log_flush();
                info!(
                    "restart: configuration settled after {} ms (waited for observation {}, store {}, user write {}, publish {}), restarting",
                    now.saturating_sub(t_req),
                    waited.observation,
                    waited.store,
                    waited.user_write,
                    waited.publish
                );
                return true;
            }
            SettleCheck::GaveUp => {
                waited.log_flush();
                warn!(
                    "restart: configuration not settled after {} ms, restarting anyway",
                    wait.kind().wait_ms()
                );
                return false;
            }
            SettleCheck::CheckAgainIn(ms) => Timer::after(Duration::from_millis(ms)).await,
        }
    }
}

#[embassy_executor::task]
pub async fn restart_task() -> ! {
    RESTART.wait().await;
    let t_req = now_ms();
    let unattended = UNATTENDED.load(Ordering::Acquire);
    let kind = restart_kind(unattended, SLOTS.is_switched());
    if unattended {
        info!("restart: unattended, waiting up to 60 s for pending writes");
    } else if kind == RestartKind::Unattended {
        info!("restart: update switched, waiting up to 60 s for pending writes");
    }
    PUBLISH_REQ.store(true, Ordering::Release);
    CORE1_WAKE.signal(());
    let mut hold = Hold::default();
    let mut waited = Waited::default();
    let mut wait = SettleWait::new(kind, t_req);
    loop {
        let settled = wait_for_settings(&mut wait, t_req, &mut hold, &mut waited).await;
        Timer::after(LOG_FLUSH).await;
        // Held until the reset, or until the next turn of this loop. Not across the flush: a store
        // under way still needs the bus quiet for its own writes.
        let quiet = crate::reader_bus::quiet().await;
        if quiet.is_none() {
            warn!("restart: the badge reader did not end its transfer, restarting anyway");
            Timer::after(LOG_FLUSH).await;
        }
        // A reset may have taken its latch or moved on to its erase, or the mark begun its erase,
        // during the flush; or a command was answered (module doc). Nothing awaits between this
        // check and the reset, and every latch move, the mark and every answer happen on this
        // core's executor.
        let now = now_ms();
        let held = held(&mut hold, now);
        become_patient(&mut wait);
        let remaining = wait.remaining_ms(now);
        // Gave up only if the bound is still passed after the check above: a switch that completed
        // during the flush made the wait patient (I12), which a reset without a check would ignore.
        let gave_up = !settled && remaining == 0;
        match after_log_flush(held, gave_up, || waited.settled(t_req, now, remaining)) {
            AfterFlush::Reset => esp_hal::system::software_reset(),
            AfterFlush::Held => info!("restart: held again after the log flush, waiting"),
            AfterFlush::Unsettled => {
                info!("restart: the configuration changed during the log flush, waiting again")
            }
        }
    }
}
