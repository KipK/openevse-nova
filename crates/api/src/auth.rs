//! Access-control witnesses (design D3, D4). A route that is not user level hands back its body
//! unparsed, as a [`crate::route::Gated`], and the body can be read only with a witness
//! minted here. The router therefore cannot answer 400/422 before access control has run
//! (precedence: 403, 404, 405, 413, 415, access, then body).
//!
//! Each witness comes from real state: [`Authorized`] from a live session
//! ([`crate::session::Sessions::authorize`]) or from a page that the installer opened
//! ([`Access`]), [`LoginGate`] from a lockout [`Attempt`]
//! (`Lockout::begin`), [`PinGate`] from a live session or from an
//! [`Unclaimed`] proof, which only [`crate::installer_auth`] builds. The `mint` constructors
//! exist only in tests; a test scans the sources for any `::mint(` call outside this file and
//! the test files.
//!
//! Installer RAPI grants (design D13) are minted here too, each with its command
//! ([`GrantedCommand`]). Their constructor is `unsafe`, and this is the only module of the crate
//! allowed to call it.

use crate::error::ApiError;
use crate::installer_auth::Unclaimed;
use crate::lockout::Attempt;
use crate::session::LiveSession;
use config::Pages;
use evse_core::charger::Charger;
use rapi::link::InstallerOutcome;
use rapi::{InstallerCommand, InstallerGrant};

/// Longest validity of an installer grant. A session revoked after a grant was issued can
/// still encode installer commands for at most this long (design D13).
pub const GRANT_TTL_MS: u64 = 10_000;

/// Who may use a route or an installer command (`m3-settings-by-subject` D1): anyone while one of
/// its pages is open, else an installer session. Access, Electrical installation and Safety are no
/// [`Pages`], so what belongs to them can only be [`Access::SESSION`].
///
/// Outside this crate it comes only with a routed call, or is [`Access::SESSION`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access(Pages);

impl Access {
    /// Always an installer session, whatever is open.
    pub const SESSION: Access = Access(Pages::NONE);

    /// Any of `pages` gives access.
    pub(crate) const fn pages(pages: Pages) -> Self {
        Self(pages)
    }

    /// The proof that one of these pages is among `open`, the pages open now.
    pub(crate) fn by_page(self, open: Pages) -> Option<OpenPage> {
        self.0.meets(open).then_some(OpenPage(()))
    }
}

#[cfg(test)]
impl Access {
    pub(crate) const fn needs_one_of(self) -> Pages {
        self.0
    }
}

/// The page of the request is open: it needs no password.
#[derive(Debug)]
pub struct OpenPage(());

/// A live installer session, or a page that the installer opened.
#[derive(Debug)]
pub struct Authorized(());

/// `/auth/pin`: a live installer session, or a unit that is unclaimed with no claim pending.
#[derive(Debug)]
pub struct PinGate(());

impl PinGate {
    /// The first PIN, on a unit that is unclaimed with no claim pending.
    pub fn claim(_proof: Unclaimed) -> Self {
        Self(())
    }

    /// A PIN change by a live installer session (the current PIN is checked afterwards).
    pub fn change(_session: Authorized) -> Self {
        Self(())
    }
}

/// `/auth/login`: not locked out, no verification in progress. It owns the admitted
/// [`Attempt`], so one attempt cannot open two gates and a gate cannot outlive its attempt.
/// [`crate::installer_auth::InstallerAuth::begin_login`] builds it only after the PIN-state
/// checks (`recovery_required`, `pin_not_set`).
#[derive(Debug)]
pub struct LoginGate(Attempt);

impl LoginGate {
    pub(crate) fn new(attempt: Attempt) -> Self {
        Self(attempt)
    }

    /// Hands the attempt to the [`crate::lockout::Verification`] that will check the PIN.
    pub(crate) fn into_attempt(self) -> Attempt {
        self.0
    }
}

impl Authorized {
    /// Minted only from a live-session proof, which `Sessions` alone can build.
    pub(crate) fn from_session(_proof: &LiveSession) -> Self {
        Self(())
    }

    pub(crate) fn from_page(_proof: OpenPage) -> Self {
        Self(())
    }
}

/// Who may send `command` (`m3-settings-by-subject` D8). Without a default arm: a new command does
/// not compile until its pages are chosen.
pub(crate) fn access_of(command: InstallerCommand) -> Access {
    match command {
        InstallerCommand::SetCurrentPersistent(_)
        | InstallerCommand::SetHardwareMax(_)
        | InstallerCommand::HeartbeatAck
        | InstallerCommand::SetCableDetection(_)
        | InstallerCommand::SetSafetyCheck(..)
        | InstallerCommand::SetServiceLevel(_)
        // On the Safety page: a trip that was cleared is a fault that nobody sees any more.
        | InstallerCommand::ResetFaultCounters => Access::SESSION,
        InstallerCommand::SetCalibration { .. } => Access::pages(Pages::ENERGY),
        InstallerCommand::SetDisplayType(_) => Access::pages(Pages::DISPLAY),
        InstallerCommand::RestartController => Access::pages(Pages::FIRMWARE),
    }
}

/// An installer command with the grant that was made for it, so that no other command can be sent
/// with this grant. [`crate::installer_auth::InstallerAuth::grant`] makes it.
#[derive(Debug)]
#[must_use = "the command is sent only by `submit`"]
pub struct GrantedCommand {
    command: InstallerCommand,
    grant: InstallerGrant,
}

impl GrantedCommand {
    /// `authorize` is asked for the access that `command` needs. The grant expires [`GRANT_TTL_MS`]
    /// after `now_ms`, the time of that check.
    #[allow(unsafe_code)]
    pub(crate) fn new(
        command: InstallerCommand,
        now_ms: u64,
        authorize: impl FnOnce(Access) -> Result<Authorized, ApiError>,
    ) -> Result<Self, ApiError> {
        let _proof: Authorized = authorize(access_of(command))?;
        // SAFETY: `_proof` shows a live installer session, or a page of this command that the
        // installer opened, at `now_ms`; the grant expires at most 10000 ms later (the contract of
        // `InstallerGrant::new`).
        let grant = unsafe { InstallerGrant::new(now_ms.saturating_add(GRANT_TTL_MS)) };
        Ok(Self { command, grant })
    }

    pub(crate) fn command(&self) -> InstallerCommand {
        self.command
    }

    /// Hands the command to the charger ([`Charger::submit_installer`]).
    pub fn submit(
        self,
        charger: &mut Charger,
        now_ms: u64,
        send_by_ms: u64,
    ) -> Result<(), InstallerOutcome> {
        charger.submit_installer(now_ms, self.command, self.grant, send_by_ms)
    }
}

#[cfg(test)]
impl GrantedCommand {
    pub(crate) fn grant(&self) -> &InstallerGrant {
        &self.grant
    }
}

#[cfg(test)]
impl Authorized {
    pub(crate) const fn mint() -> Self {
        Self(())
    }
}

#[cfg(test)]
impl PinGate {
    pub(crate) const fn mint() -> Self {
        Self(())
    }
}

#[cfg(test)]
impl LoginGate {
    pub(crate) fn mint() -> Self {
        Self(Attempt::detached())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::string::String;
    use std::vec::Vec;
    use std::{fs, path::Path};

    fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path.to_string_lossy().into_owned();
                out.push((name, fs::read_to_string(&path).unwrap()));
            }
        }
    }

    /// Only `auth.rs` and test code may mint a witness: a handler module that did would bypass
    /// access control. Installer grants are created by `auth.rs` alone (the compiler enforces
    /// it too, design D13).
    #[test]
    fn witnesses_are_minted_only_by_auth_and_tests() {
        let mut files = Vec::new();
        sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        assert!(files.len() >= 6);
        for (name, text) in &files {
            let allowed = name.ends_with("/auth.rs") || name.ends_with("/tests.rs");
            let needle = ["::mint", "("].concat();
            assert!(allowed || !text.contains(&needle), "{name} mints a witness");
            let grant = ["InstallerGrant", "::new"].concat();
            assert!(
                name.ends_with("/auth.rs") || !text.contains(&grant),
                "{name} creates an installer grant"
            );
        }
    }
}
