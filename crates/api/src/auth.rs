//! Access-control witnesses (design D3, D4). A route that is not user level hands back its body
//! unparsed, as a [`crate::route::Pending`], and the body can be read only with a witness
//! minted here. The router therefore cannot answer 400/422 before access control has run
//! (precedence: 403, 404, 405, 413, 415, access, then body).
//!
//! Each witness comes from real state: [`Authorized`] from a live session
//! ([`crate::session::Sessions::authorize`]), [`LoginGate`] from a lockout [`Attempt`]
//! ([`crate::lockout::Lockout::begin`]), [`PinGate`] from a live session or from an
//! [`Unclaimed`] proof, which only [`crate::installer_auth`] builds. The `mint` constructors
//! exist only in tests; a test scans the sources for any `::mint(` call outside this file and
//! the test files.

use crate::installer_auth::Unclaimed;
use crate::lockout::Attempt;

/// A live installer session.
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
    pub(crate) fn from_session(_proof: &crate::session::LiveSession) -> Self {
        Self(())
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
    /// access control.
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
        }
    }
}
