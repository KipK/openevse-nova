//! The installer command on its way from an HTTP handler to the link of the charger loop, and its
//! outcome on the way back (change `m3-cable-current-detection`, D9). One slot, in the critical
//! section of [`Slots`]: what it is refused for, and what is refused for it, are decided in the same
//! step as it is taken.
//!
//! | Step | Written by | Ends by |
//! |---|---|---|
//! | asked | the handler ([`Slots::ask_installer`]) | the charger loop takes it, or the handler withdraws it: it is then never sent |
//! | in the link | the charger loop ([`Slots::installer_to_link`]) | the link, which ends every command |
//! | ended | the charger loop ([`Slots::installer_from_link`]) | the handler takes the outcome |
//!
//! A handler that gives up or goes away drops its [`InstallerWait`]. A command that is in the link
//! then keeps the slot until the link has ended it, and its outcome is dropped: no other request can
//! read it. A restart of Nova forgets all of it; the next sync reads the settings.

use evse_core::charger::Charger;
use rapi::link::{
    InstallerNotSent, InstallerOutcome, INSTALLER_RESTART_WAIT_MS, INSTALLER_SEND_WINDOW_MS,
};
use rapi::InstallerCommand;

use super::{Latch, Slots, Table};
use crate::auth::GrantedCommand;
use crate::error::ApiError;

/// A setting is answered within this time of its request.
const ANSWER_MS: u64 = 12_000;
/// A restart of the controller too: the time to send it, then the time that the link waits for the
/// start.
const RESTART_ANSWER_MS: u64 = INSTALLER_SEND_WINDOW_MS + INSTALLER_RESTART_WAIT_MS;

#[derive(Debug)]
pub(super) struct Request {
    id: u32,
    command: InstallerCommand,
    asked_at_ms: u64,
    step: Step,
}

#[derive(Debug)]
enum Step {
    Asked(GrantedCommand),
    InLink { abandoned: bool },
    Ended(InstallerOutcome),
}

impl Request {
    fn restarts(&self) -> bool {
        self.command == InstallerCommand::RestartController
    }

    fn answer_by_ms(&self) -> u64 {
        let wait_ms = if self.restarts() {
            RESTART_ANSWER_MS
        } else {
            ANSWER_MS
        };
        self.asked_at_ms.saturating_add(wait_ms)
    }

    fn send_by_ms(&self) -> u64 {
        self.asked_at_ms.saturating_add(INSTALLER_SEND_WINDOW_MS)
    }
}

impl Table {
    /// Something else has the charger or is about to restart Nova. The link knows of the factory
    /// reset and of the update hold only, and lets go of the hold after 400 s.
    fn holds_installer(&self) -> bool {
        self.latch != Latch::Open
            || self.switched
            || self.uploading
            || self.update_hold != 0
            || self.nova_restarts
    }

    /// As [`Table::holds_installer`], or an installer command has not ended: what the reset from
    /// the board does not wait for (`m4-physical-recovery` D3).
    pub(super) fn refuses_reset_at_board(&self) -> bool {
        self.holds_installer() || self.installer_running().is_some()
    }

    /// The command that has not ended.
    fn installer_running(&self) -> Option<&Request> {
        self.installer
            .as_ref()
            .filter(|r| !matches!(r.step, Step::Ended(_)))
    }

    pub(super) fn controller_restarting(&self) -> bool {
        self.installer_running().is_some_and(Request::restarts)
    }
}

/// An upload that was admitted. Dropping it says that it is over.
#[derive(Debug)]
pub(crate) struct Uploading<'a>(&'a Slots);

impl Drop for Uploading<'_> {
    fn drop(&mut self) {
        self.0.with_table(|t| t.uploading = false);
    }
}

impl Slots {
    /// Something holds the command path: a factory reset, an update or a pending restart. What
    /// the board's button asks for is then ignored, and an access point it opened stays as it is
    /// (`m4-physical-recovery` design D2).
    pub fn is_held(&self) -> bool {
        self.with_table(|t| t.holds_installer())
    }

    /// A firmware update runs, by file or by download, or has switched and waits for its restart.
    /// Not a factory reset, unlike [`Slots::is_held`].
    pub fn is_updating(&self) -> bool {
        self.with_table(|t| t.uploading || t.switched)
    }

    /// Handler, before it takes a grant: why a command asked at `now_ms` cannot go. `synced`: the
    /// link, as last published. A link that is not synced is said first, so that a controller that
    /// restarts again and again does not answer `Busy` for good; but the command that waits for it
    /// is said before, for as long as it can still be answered.
    pub(crate) fn installer_free(&self, synced: bool, now_ms: u64) -> Result<(), InstallerNotSent> {
        self.with_table(|t| {
            let taken = t.installer.as_ref();
            if !synced && taken.is_none_or(|r| now_ms >= r.answer_by_ms()) {
                Err(InstallerNotSent::LinkNotReady)
            } else if taken.is_some() || t.holds_installer() {
                Err(InstallerNotSent::Busy)
            } else {
                Ok(())
            }
        })
    }

    /// Handler: `granted` is for the charger loop, which the glue then wakes. `now_ms`: the time of
    /// the HTTP request, on the clock that both cores read.
    pub(crate) fn ask_installer(
        &self,
        granted: GrantedCommand,
        now_ms: u64,
    ) -> Result<InstallerWait<'_>, InstallerNotSent> {
        self.with_table(|t| {
            if t.installer.is_some() || t.holds_installer() {
                return Err(InstallerNotSent::Busy);
            }
            t.installer_id = t.installer_id.wrapping_add(1);
            let command = granted.command();
            t.installer = Some(Request {
                id: t.installer_id,
                command,
                asked_at_ms: now_ms,
                step: Step::Asked(granted),
            });
            Ok(InstallerWait {
                slots: self,
                id: t.installer_id,
                command,
            })
        })
    }

    /// Charger loop, once per turn before its first frame: hands a command that was asked to the
    /// link. Everything that the request was checked for is checked again, in one critical section
    /// with the submission. Like [`Slots::run`], a short call that waits for nothing.
    pub fn installer_to_link(&self, charger: &mut Charger, now_ms: u64) {
        self.with_table(|t| {
            let held = t.holds_installer();
            let latched = t.latch != Latch::Open;
            let Some(request) = t.installer.as_mut() else {
                return;
            };
            let send_by_ms = request.send_by_ms();
            let in_link = Step::InLink { abandoned: false };
            let granted = match core::mem::replace(&mut request.step, in_link) {
                Step::Asked(granted) => granted,
                other => {
                    request.step = other;
                    return;
                }
            };
            charger.hold_local_resume(latched);
            let submitted = if held {
                Err(InstallerOutcome::NotSent(InstallerNotSent::Busy))
            } else {
                granted.submit(charger, now_ms, send_by_ms)
            };
            if let Err(outcome) = submitted {
                request.step = Step::Ended(outcome);
            }
        });
    }

    /// Charger loop, after each frame that it sent and each input of the charger: takes the outcome
    /// of the command in the link, if it ended. `publish` runs first: it must publish what the
    /// charger now reads ([`crate::controller::ControllerView`]), which the handler answers with.
    pub fn installer_from_link(&self, charger: &mut Charger, publish: impl FnOnce(&Charger)) {
        let in_link = self.with_table(|t| {
            let step = t.installer.as_ref().map(|r| &r.step);
            matches!(step, Some(Step::InLink { .. }))
        });
        if !in_link {
            return;
        }
        let Some(outcome) = charger.take_installer_outcome() else {
            return;
        };
        publish(charger);
        self.with_table(|t| match t.installer.as_mut().map(|r| &mut r.step) {
            Some(Step::InLink { abandoned: true }) => t.installer = None,
            Some(step) => *step = Step::Ended(outcome),
            None => {}
        });
    }

    /// A restart of the controller was asked and has not ended: Nova does not restart.
    pub fn controller_restarting(&self) -> bool {
        self.with_table(|t| t.controller_restarting())
    }

    /// Nova is about to restart, whoever asked for it: no installer command goes any more.
    pub fn nova_restarts(&self) {
        self.with_table(|t| t.nova_restarts = true);
    }

    /// [`Slots::nova_restarts`] for a client: 503 `busy` while the controller restarts, or while a
    /// factory reset pauses the charger.
    pub(crate) fn accept_restart(&self) -> Result<(), ApiError> {
        self.with_table(|t| {
            if t.latch == Latch::Pausing || t.controller_restarting() {
                return Err(ApiError::Busy);
            }
            t.nova_restarts = true;
            Ok(())
        })
    }

    /// A factory reset is under way, a language is downloaded or removed, or an installer command
    /// can still be answered: no upload starts. A foreign image is written without an update hold, so the link could not stop a
    /// command that waits. After the time of its answer a command has left or never will, and the
    /// link may keep it for long: a controller that starts again and again must not stop updates.
    pub(crate) fn refuses_upload(&self, now_ms: u64) -> bool {
        self.with_table(|t| {
            let running = t.installer_running();
            t.latch != Latch::Open
                || t.language
                || running.is_some_and(|r| now_ms < r.answer_by_ms())
        })
    }

    /// The upload that just took the update latch.
    pub(crate) fn begin_upload(&self) -> Uploading<'_> {
        self.with_table(|t| t.uploading = true);
        Uploading(self)
    }
}

/// A language that is downloaded or removed. Dropping it says that it is over.
#[derive(Debug)]
#[must_use = "dropping it says that the language is done"]
pub struct LanguageJob<'a>(&'a Slots);

impl<'a> LanguageJob<'a> {
    pub(crate) fn slots(&self) -> &'a Slots {
        self.0
    }
}

impl Drop for LanguageJob<'_> {
    fn drop(&mut self) {
        self.0.with_table(|t| t.language = false);
    }
}

impl Slots {
    /// One language at a time, never beside an update, a factory reset or a pending restart: 409
    /// `update_in_progress`, 503 `busy`. Checked and taken in one step.
    pub(crate) fn begin_language(&self) -> Result<LanguageJob<'_>, ApiError> {
        self.with_table(|t| {
            if t.uploading || t.switched {
                return Err(ApiError::UpdateInProgress);
            }
            if t.latch != Latch::Open || t.nova_restarts || t.language {
                return Err(ApiError::Busy);
            }
            t.language = true;
            Ok(())
        })?;
        Ok(LanguageJob(self))
    }

    /// Whether one runs: a restart waits for it as for a store, within its own bound, so that it does
    /// not fall between two of its last flash calls.
    pub fn language_runs(&self) -> bool {
        self.with_table(|t| t.language)
    }

    /// A factory reset or a restart was asked: a download ends, so that they follow their rules.
    pub(crate) fn language_must_end(&self) -> bool {
        self.with_table(|t| t.latch != Latch::Open || t.nova_restarts)
    }
}

/// The handler's wait for a command that it asked. Kept across its `.await`s: a reference, a number
/// and the command, no body and no lock.
#[derive(Debug)]
#[must_use = "dropping it gives the command up"]
pub struct InstallerWait<'a> {
    slots: &'a Slots,
    id: u32,
    command: InstallerCommand,
}

impl InstallerWait<'_> {
    pub(crate) fn command(&self) -> InstallerCommand {
        self.command
    }

    /// The outcome, once: `None` while it is still to come. A command that the charger loop did not
    /// take in time is withdrawn, so that it is never sent. [`InstallerOutcome::Unknown`] when the
    /// link has not ended it in time.
    pub(crate) fn poll(&self, now_ms: u64) -> Option<InstallerOutcome> {
        self.slots.with_table(|t| {
            let Some(request) = t.installer.as_ref().filter(|r| r.id == self.id) else {
                return Some(InstallerOutcome::Unknown);
            };
            let outcome = match request.step {
                Step::Ended(outcome) => outcome,
                Step::Asked(_) if now_ms >= request.send_by_ms() => {
                    InstallerOutcome::NotSent(InstallerNotSent::Expired)
                }
                Step::InLink { .. } if now_ms >= request.answer_by_ms() => {
                    return Some(InstallerOutcome::Unknown);
                }
                Step::Asked(_) | Step::InLink { .. } => return None,
            };
            t.installer = None;
            Some(outcome)
        })
    }
}

impl Drop for InstallerWait<'_> {
    fn drop(&mut self) {
        self.slots.with_table(|t| {
            let Some(request) = t.installer.as_mut().filter(|r| r.id == self.id) else {
                return;
            };
            match &mut request.step {
                Step::InLink { abandoned } => *abandoned = true,
                Step::Asked(_) | Step::Ended(_) => t.installer = None,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use evse_core::charger::{Command, Mode};

    use super::*;

    #[test]
    fn is_held_under_a_reset_an_update_or_a_pending_restart() {
        let slots = Slots::new();
        assert!(!slots.is_held());
        let off = Command::SetMode(Mode::Off);
        let reset = slots.submit_exclusive(off, 0).expect("a free slot");
        assert!(slots.is_held(), "factory reset");
        drop(reset);
        assert!(!slots.is_held());
        let upload = slots.begin_upload();
        assert!(slots.is_held(), "upload");
        drop(upload);
        assert!(!slots.is_held());
        let hold = slots.raise_hold(1);
        assert!(slots.is_held(), "update hold");
        drop(hold);
        assert!(!slots.is_held());
        slots.nova_restarts();
        assert!(slots.is_held(), "pending restart");
    }

    #[test]
    fn is_held_after_a_firmware_switch() {
        let slots = Slots::new();
        slots.enter_switched(1).expect("nothing under way");
        assert!(slots.is_held());
    }

    /// What must refuse a reset from the board, taken first: no latch, no slot, and nothing starts
    /// once it has ended. An installer command is in `tests/handlers/controller.rs`.
    #[test]
    fn a_reset_at_the_board_yields_to_what_holds_the_command_path() {
        fn refused(slots: &Slots, why: &str) {
            let latch = slots.latch();
            assert!(slots.submit_exclusive_at_board(0).is_none(), "{why}");
            assert_eq!(slots.latch(), latch, "{why}");
            assert_eq!(slots.free_count(), super::super::SLOTS, "{why}: no slot");
        }
        let slots = Slots::new();
        let upload = slots.begin_upload();
        refused(&slots, "upload");
        drop(upload);
        let hold = slots.raise_hold(1);
        refused(&slots, "update hold");
        drop(hold);
        slots.enter_switched(1).expect("nothing under way");
        refused(&slots, "switched");
        slots.leave_switched();
        let (reset, pending, _) = slots.submit_exclusive_at_board(0).expect("free again");
        drop(pending);
        refused(&slots, "another reset");
        let order = reset.accept_erase();
        refused(&slots, "erase accepted");
        drop(order);
        refused(&slots, "erase ordered");
        let slots = Slots::new();
        slots.nova_restarts();
        refused(&slots, "pending restart");
    }

    /// The other order: the reset from the board has the latch, and what comes then is refused. A
    /// restart that nobody asked for is not, and waits (`restart_waits_for_reset`).
    #[test]
    fn a_reset_at_the_board_keeps_the_command_path() {
        let slots = Slots::new();
        let off = Command::SetMode(Mode::Off);
        let (reset, pending, queued) = slots.submit_exclusive_at_board(5).expect("free");
        assert_eq!(queued.command, off);
        assert_eq!(slots.latch(), Latch::Pausing);
        assert!(slots.submit(off, 5).is_none(), "even another Off");
        assert!(slots.submit_exclusive(off, 5).is_none(), "HTTP reset");
        assert!(slots.submit_exclusive_at_board(5).is_none());
        assert!(slots.refuses_upload(5), "upload");
        assert!(slots.enter_switched(1).is_err(), "switch");
        assert!(slots.accept_restart().is_err(), "installer restart");
        assert!(slots.installer_free(true, 5).is_err(), "installer command");
        slots.nova_restarts();
        assert!(crate::reset::restart_waits_for_reset(
            slots.latch(),
            false,
            false
        ));
        drop((reset, pending));
        assert_eq!(slots.latch(), Latch::Open);
        assert_eq!(slots.free_count(), super::super::SLOTS);
    }

    /// The last free slot is kept for a stop, so Off finds it. With none left, nothing is latched.
    #[test]
    fn a_reset_at_the_board_needs_a_slot() {
        let slots = Slots::new();
        let other = Command::SetPermanentLimit { limit_ma: 10_000 };
        let _waiting: [_; super::super::SLOTS - 1] =
            core::array::from_fn(|_| slots.submit(other, 0).expect("a slot"));
        let last = slots.submit_exclusive_at_board(0);
        assert!(last.is_some(), "the slot kept for a stop");
        drop(last);
        let _stop = slots.submit(Command::SetMode(Mode::Off), 0).expect("kept");
        assert!(slots.submit_exclusive_at_board(0).is_none());
        assert_eq!(slots.latch(), Latch::Open);
    }
}
