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
//!
//! Installer RAPI grants (design D13) are minted here too, by [`Sessions::grant`]. Their
//! constructor is `unsafe`, and this is the only module of the crate allowed to call it.

use crate::error::ApiError;
use crate::installer_auth::Unclaimed;
use crate::lockout::Attempt;
use crate::session::{LiveSession, Sessions};
use rapi::InstallerGrant;

/// Longest validity of an installer grant. A session revoked after a grant was issued can
/// still encode installer commands for at most this long (design D13).
pub const GRANT_TTL_MS: u64 = 10_000;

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

impl Sessions {
    /// One installer grant for the live session the `Authorization` header names, expiring
    /// [`GRANT_TTL_MS`] after `now_ms`. Missing, malformed, unknown and expired tokens get 401
    /// and no grant. The idle timer is not refreshed.
    #[allow(unsafe_code)]
    pub fn grant(
        &mut self,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<InstallerGrant, ApiError> {
        let _proof: LiveSession = self.live(authorization, now_ms)?;
        // SAFETY: `_proof` shows a live installer session at `now_ms`, and the grant expires
        // at most 10000 ms later (the contract of `InstallerGrant::new`).
        Ok(unsafe { InstallerGrant::new(now_ms.saturating_add(GRANT_TTL_MS)) })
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

    mod grant {
        use super::super::*;
        use crate::lockout::PinMatched;
        use crate::session::Token;
        use rapi::{EncodeError, InstallerCommand, SeqId};
        use std::format;
        use std::vec::Vec;

        fn bearer(t: &Token) -> Vec<u8> {
            format!("Bearer {}", t.as_str()).into_bytes()
        }

        fn encode_at(grant: InstallerGrant, now_ms: u64) -> Result<rapi::Frame, EncodeError> {
            InstallerCommand::SetCurrentPersistent(16).encode(SeqId::FIRST, grant, now_ms)
        }

        #[test]
        fn a_live_session_gets_a_grant_valid_for_10_s() {
            let mut s = Sessions::new();
            let h = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
            let now = 5_000;
            let g = s.grant(Some(&h), now).unwrap();
            assert!(encode_at(g, now + GRANT_TTL_MS - 1).is_ok());
            let g = s.grant(Some(&h), now).unwrap();
            assert_eq!(
                encode_at(g, now + GRANT_TTL_MS),
                Err(EncodeError::GrantExpired)
            );
        }

        #[test]
        fn scenario_grant_outside_a_session() {
            let mut s = Sessions::new();
            let unknown = b"Bearer 09090909090909090909090909090909".as_slice();
            assert_eq!(
                s.grant(Some(unknown), 0).unwrap_err(),
                ApiError::Unauthorized
            );
            assert_eq!(s.grant(None, 0).unwrap_err(), ApiError::Unauthorized);
            // Idle-expired (601 s unused) and logged-out tokens.
            let h = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
            assert_eq!(
                s.grant(Some(&h), 601_000).unwrap_err(),
                ApiError::Unauthorized
            );
            let h = bearer(&s.login(PinMatched::for_tests(), [2; 16], 0));
            s.logout(Some(&h), 1).unwrap();
            assert_eq!(s.grant(Some(&h), 2).unwrap_err(), ApiError::Unauthorized);
        }

        #[test]
        fn a_grant_does_not_refresh_the_idle_timer() {
            let mut s = Sessions::new();
            let h = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
            assert!(s.grant(Some(&h), 600_000).is_ok());
            assert!(s.grant(Some(&h), 600_001).is_err());
        }
    }
}
