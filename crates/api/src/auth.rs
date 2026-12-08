//! Access-control witnesses (design D3, D4). A route that is not user level hands back its body
//! unparsed, as a [`crate::route::Pending`], and the body can be read only with a witness
//! minted here. The router therefore cannot answer 400/422 before access control has run
//! (precedence: 403, 404, 405, 413, 415, access, then body).
//!
//! The constructors are the stub of task 4.x: sessions, the lockout and the PIN state will mint
//! them after the real checks. Nothing outside this crate can build one.

/// A live installer session.
#[derive(Debug)]
pub struct Authorized(());

/// `/auth/pin`: a live installer session, or a unit that is still unclaimed.
#[derive(Debug)]
pub struct PinGate(());

/// `/auth/login`: not locked out, credentials not lost, no verification in progress.
#[derive(Debug)]
pub struct LoginGate(());

#[allow(dead_code)] // minted by the auth layer (tasks 4.x); built by the tests until then
impl Authorized {
    pub(crate) const fn mint() -> Self {
        Self(())
    }
}

#[allow(dead_code)] // see above
impl PinGate {
    pub(crate) const fn mint() -> Self {
        Self(())
    }
}

#[allow(dead_code)] // see above
impl LoginGate {
    pub(crate) const fn mint() -> Self {
        Self(())
    }
}
