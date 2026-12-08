//! Access-control witnesses (design D3, D4). A route that is not user level hands back its body
//! unparsed, as a [`crate::route::Pending`], and the body can be read only with a witness
//! minted here. The router therefore cannot answer 400/422 before access control has run
//! (precedence: 403, 404, 405, 413, 415, access, then body).
//!
//! The constructors are the stub of task 4.x: sessions, the lockout and the PIN state will mint
//! them after the real checks. Until then only test code can build one, and a test scans the
//! sources for any other `::mint(` call.

/// A live installer session.
#[derive(Debug)]
pub struct Authorized(());

/// `/auth/pin`: a live installer session, or a unit that is still unclaimed.
#[derive(Debug)]
pub struct PinGate(());

/// `/auth/login`: not locked out, credentials not lost, no verification in progress.
#[derive(Debug)]
pub struct LoginGate(());

impl Authorized {
    /// Minted only from a live-session proof, which `Sessions` alone can build.
    pub fn from_session(_proof: &crate::session::LiveSession) -> Self {
        Self(())
    }
}

impl LoginGate {
    /// Minted only from an admitted lockout attempt. Task 4.4 adds the credentials-state check
    /// (`recovery_required`) in front of this.
    pub fn from_attempt(_proof: &crate::lockout::Attempt) -> Self {
        Self(())
    }
}

#[cfg(test)] // 4.x replaces these with constructors taking the session, lockout or PIN state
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
    pub(crate) const fn mint() -> Self {
        Self(())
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
