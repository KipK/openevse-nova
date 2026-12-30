//! Installer sessions (design D11): RAM only, at most 2, idle 600 s, absolute 3600 s.
//!
//! The token is 16 bytes of caller-supplied randomness (the firmware passes hardware RNG
//! output), shown as 32 lowercase hex characters and compared in constant time. Time is
//! injected as monotonic milliseconds.

use crate::auth::Authorized;
use crate::error::ApiError;
use crate::lockout::PinMatched;
use crate::pin::ct_eq;
use core::fmt;

pub const MAX_SESSIONS: usize = 2;
pub const IDLE_TIMEOUT_S: u32 = 600;
pub const ABSOLUTE_TIMEOUT_S: u32 = 3600;
const TOKEN_LEN: usize = 32;

/// Proof that a token matched a live session; only this module can build one. It lets
/// [`crate::auth`] mint [`Authorized`] without exposing a free constructor.
#[derive(Debug)]
pub(crate) struct LiveSession(());

/// The bearer token handed to the client once, at login. `Debug` hides it.
pub struct Token([u8; TOKEN_LEN]);

impl Token {
    pub fn as_str(&self) -> &str {
        // Hex digits only, built by `hex_encode`.
        core::str::from_utf8(&self.0).unwrap_or_default()
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

#[derive(Clone, Copy)]
struct Slot {
    token: [u8; TOKEN_LEN],
    created_ms: u64,
    last_used_ms: u64,
}

impl Slot {
    fn live(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_used_ms) <= u64::from(IDLE_TIMEOUT_S) * 1000
            && now_ms.saturating_sub(self.created_ms) <= u64::from(ABSOLUTE_TIMEOUT_S) * 1000
    }
}

#[derive(Default)]
pub struct Sessions {
    slots: [Option<Slot>; MAX_SESSIONS],
}

impl fmt::Debug for Sessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sessions")
            .field("count", &self.slots.iter().flatten().count())
            .finish()
    }
}

/// Lower-case hex; `HEX` is twice the length of `bytes`.
pub(crate) fn hex_encode<const HEX: usize>(bytes: &[u8]) -> [u8; HEX] {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; HEX];
    for ([high, low], b) in out.as_chunks_mut().0.iter_mut().zip(bytes) {
        *high = DIGITS[usize::from(b >> 4)];
        *low = DIGITS[usize::from(b & 15)];
    }
    out
}

/// The token of `Bearer <token>`; the scheme is case-insensitive (RFC 7235).
pub(crate) fn bearer_token(header: &[u8]) -> Option<&[u8]> {
    let (scheme, token) = header.split_at_checked(7)?;
    scheme.eq_ignore_ascii_case(b"bearer ").then_some(token)
}

impl Sessions {
    pub const fn new() -> Self {
        Self {
            slots: [None; MAX_SESSIONS],
        }
    }

    /// Opens a session after a successful PIN check, which `matched` proves. Expired sessions are dropped first; when
    /// both slots are still live the oldest is revoked.
    pub(crate) fn login(&mut self, _matched: PinMatched, random: [u8; 16], now_ms: u64) -> Token {
        self.expire(now_ms);
        let index = self
            .slots
            .iter()
            .position(Option::is_none)
            .or_else(|| {
                self.slots
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, s)| s.map_or(0, |s| s.created_ms))
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        let token = hex_encode(&random);
        self.slots[index] = Some(Slot {
            token,
            created_ms: now_ms,
            last_used_ms: now_ms,
        });
        Token(token)
    }

    /// Checks an `Authorization` header value (`Bearer <token>`) and refreshes the idle timer.
    /// Missing, malformed, unknown and expired tokens all give the same 401.
    pub fn authorize(
        &mut self,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<Authorized, ApiError> {
        let index = self.find(authorization, now_ms)?;
        if let Some(slot) = self.slots[index].as_mut() {
            slot.last_used_ms = now_ms;
        }
        Ok(Authorized::from_session(&LiveSession(())))
    }

    /// [`Sessions::authorize`] without refreshing the idle timer, for the grant of an installer
    /// command.
    pub(crate) fn check(
        &mut self,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<Authorized, ApiError> {
        self.find(authorization, now_ms)?;
        Ok(Authorized::from_session(&LiveSession(())))
    }

    /// Ends the session the header names; its token gets 401 afterwards.
    pub fn logout(&mut self, authorization: Option<&[u8]>, now_ms: u64) -> Result<(), ApiError> {
        let index = self.find(authorization, now_ms)?;
        self.slots[index] = None;
        Ok(())
    }

    /// PIN change and factory reset end every session.
    pub fn revoke_all(&mut self) {
        self.slots = [None; MAX_SESSIONS];
    }

    /// A session that has not expired by idle or absolute time at `now_ms`, judged from the
    /// expiry clock, not from presence in the table (an expired entry may still be there until
    /// the next login or lookup removes it).
    pub fn has_live(&self, now_ms: u64) -> bool {
        self.slots.iter().flatten().any(|s| s.live(now_ms))
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    fn expire(&mut self, now_ms: u64) {
        for slot in &mut self.slots {
            if slot.is_some_and(|s| !s.live(now_ms)) {
                *slot = None;
            }
        }
    }

    fn find(&mut self, authorization: Option<&[u8]>, now_ms: u64) -> Result<usize, ApiError> {
        let token = authorization
            .and_then(bearer_token)
            .filter(|t| t.len() == TOKEN_LEN)
            .ok_or(ApiError::Unauthorized)?;
        self.expire(now_ms);
        // Every slot is compared, so timing does not reveal which one matched.
        let mut found = None;
        for (i, slot) in self.slots.iter().enumerate() {
            if let Some(s) = slot {
                if ct_eq(&s.token, token) {
                    found = Some(i);
                }
            }
        }
        found.ok_or(ApiError::Unauthorized)
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::*;
    use crate::route::{dispatch, Call, InstallerCall, Request};
    use alloc::format;
    use alloc::vec::Vec;
    use evse_core::charger::Command;

    fn bearer(t: &Token) -> Vec<u8> {
        format!("Bearer {}", t.as_str()).into_bytes()
    }

    #[test]
    fn token_is_32_lowercase_hex_of_the_injected_bytes() {
        let mut s = Sessions::new();
        let t = s.login(PinMatched::for_tests(), [0xAB; 16], 0);
        assert_eq!(t.as_str(), "abababababababababababababababab");
        let t = s.login(
            PinMatched::for_tests(),
            *b"\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\xff",
            0,
        );
        assert_eq!(t.as_str(), "000102030405060708090a0b0c0d0eff");
    }

    #[test]
    fn scenario_idle_expiry() {
        let mut s = Sessions::new();
        let h = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
        assert!(s.authorize(Some(&h), 600_000).is_ok());
        // Idle clock restarts at each use: 600 s later is still fine, 601 s after the last is not.
        assert!(s.authorize(Some(&h), 600_000 + 600_000).is_ok());
        assert_eq!(
            s.authorize(Some(&h), 1_200_000 + 601_000).unwrap_err(),
            ApiError::Unauthorized
        );
    }

    #[test]
    fn unused_token_is_dead_after_601_s() {
        let mut s = Sessions::new();
        let h = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
        assert_eq!(
            s.authorize(Some(&h), 601_000).unwrap_err(),
            ApiError::Unauthorized
        );
    }

    #[test]
    fn absolute_expiry_applies_despite_activity() {
        let mut s = Sessions::new();
        let h = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
        let mut now = 0;
        while now < 3_600_000 {
            now += 500_000;
            assert!(s.authorize(Some(&h), now.min(3_600_000)).is_ok());
            now = now.min(3_600_000);
        }
        assert_eq!(
            s.authorize(Some(&h), 3_601_000).unwrap_err(),
            ApiError::Unauthorized
        );
    }

    #[test]
    fn scenario_third_login() {
        let mut s = Sessions::new();
        let a = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
        let b = bearer(&s.login(PinMatched::for_tests(), [2; 16], 1000));
        let c = bearer(&s.login(PinMatched::for_tests(), [3; 16], 2000));
        assert!(s.authorize(Some(&a), 3000).is_err());
        assert!(s.authorize(Some(&b), 3000).is_ok());
        assert!(s.authorize(Some(&c), 3000).is_ok());
    }

    #[test]
    fn login_reuses_a_slot_freed_by_expiry_instead_of_evicting_a_live_session() {
        let mut s = Sessions::new();
        let a = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
        let b = bearer(&s.login(PinMatched::for_tests(), [2; 16], 500_000));
        assert!(s.authorize(Some(&b), 1_000_000).is_ok()); // a idle since 0 -> expired
        let c = bearer(&s.login(PinMatched::for_tests(), [3; 16], 1_000_000));
        assert!(s.authorize(Some(&a), 1_000_000).is_err());
        assert!(s.authorize(Some(&b), 1_000_000).is_ok());
        assert!(s.authorize(Some(&c), 1_000_000).is_ok());
    }

    #[test]
    fn scenario_logout() {
        let mut s = Sessions::new();
        let h = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
        assert!(s.logout(Some(&h), 10).is_ok());
        assert_eq!(
            s.authorize(Some(&h), 20).unwrap_err(),
            ApiError::Unauthorized
        );
        assert!(s.is_empty());
    }

    #[test]
    fn revoke_all_ends_every_session() {
        let mut s = Sessions::new();
        let a = bearer(&s.login(PinMatched::for_tests(), [1; 16], 0));
        let b = bearer(&s.login(PinMatched::for_tests(), [2; 16], 0));
        s.revoke_all();
        assert!(s.authorize(Some(&a), 1).is_err());
        assert!(s.authorize(Some(&b), 1).is_err());
    }

    #[test]
    fn malformed_headers_are_unauthorized() {
        let mut s = Sessions::new();
        let t = s.login(PinMatched::for_tests(), [1; 16], 0);
        let tok = t.as_str().as_bytes();
        let basic = [b"Basic ".as_slice(), tok].concat();
        let short = b"Bearer abab".as_slice();
        let bad = b"Bearer 0101010101010101010101010101010x".as_slice();
        for h in [None, Some(basic.as_slice()), Some(short), Some(bad)] {
            assert_eq!(s.authorize(h, 1).unwrap_err(), ApiError::Unauthorized);
        }
    }

    #[test]
    fn bearer_scheme_is_case_insensitive() {
        let mut s = Sessions::new();
        let t = s.login(PinMatched::for_tests(), [1; 16], 0);
        for scheme in ["bearer ", "BEARER ", "BeArEr "] {
            let h = [scheme.as_bytes(), t.as_str().as_bytes()].concat();
            assert!(s.authorize(Some(&h), 1).is_ok());
        }
    }

    #[test]
    fn login_flow_from_a_matched_verification_to_an_authorized_request() {
        use crate::lockout::{Lockout, Step, Verification};
        let record = crate::pin::PinHasher::new(b"482916", [3; 16], 1000)
            .unwrap()
            .step(u32::MAX)
            .unwrap();
        let mut lockout = Lockout::new();
        let v = Verification::new(lockout.begin(0).unwrap(), &record, b"482916");
        let Step::Matched(m) = v.step(&mut lockout, u32::MAX, 0) else {
            panic!("PIN should match");
        };
        let mut s = Sessions::new();
        let h = bearer(&s.login(m, [5; 16], 0));
        assert!(s.authorize(Some(&h), 1).is_ok());
    }

    #[test]
    fn debug_never_shows_the_token() {
        let mut s = Sessions::new();
        let t = s.login(PinMatched::for_tests(), [0xAB; 16], 0);
        assert!(!format!("{t:?}").contains("abab"));
        assert!(!format!("{s:?}").contains("abab"));
    }

    fn request<'a>(method: &'a [u8], path: &'a [u8], body: &'a [u8]) -> Request<'a> {
        Request {
            method,
            path,
            host: Some(b"nova-a1b2c3.local"),
            origin: None,
            content_type: Some(b"application/json"),
            authorization: None,
            query: &[],
            websocket_upgrade: false,
            body,
        }
    }

    #[test]
    fn scenario_user_command_without_a_token() {
        let policy = crate::guard::HostPolicy {
            hostname: "nova-a1b2c3",
            ipv4: &[],
            extra_host_names: &[],
        };
        let r = request(b"POST", b"/api/v1/commands/mode", br#"{"mode":"off"}"#);
        let call = dispatch(&policy, &r).unwrap();
        assert!(matches!(call, Call::Command(Command::SetMode(_))));
    }

    #[test]
    fn scenario_installer_resource_without_a_token() {
        let policy = crate::guard::HostPolicy {
            hostname: "nova-a1b2c3",
            ipv4: &[],
            extra_host_names: &[],
        };
        let r = request(b"GET", b"/api/v1/installer/limits", b"");
        let call = dispatch(&policy, &r).unwrap();
        assert!(matches!(
            call,
            Call::Installer(InstallerCall::GetLimits(_), _)
        ));
        let mut s = Sessions::new();
        let err = s.authorize(r.authorization, 0).unwrap_err();
        assert_eq!((err.status(), err.code()), (401, "unauthorized"));
    }
}
