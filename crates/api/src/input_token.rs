//! The token that sends readings over HTTP (`m3-http-inputs` D2): 32 random bytes, shown once as 64
//! lower-case hex digits and stored as their SHA-256. It opens nothing else, and an installer session
//! never stands for it.
//!
//! **A report** shows it to [`authorize`], the only maker of [`InputAuthorized`]. No code outside this
//! module makes one:
//! ```compile_fail,E0423
//! let _ = api::input_token::InputAuthorized(core::marker::PhantomData); // private
//! ```
//!
//! **A change** (issue or revoke) starts with a session and the PIN, both checked by
//! [`crate::installer_auth::InstallerAuth::begin_token_change`] and `settle_token_change`, which
//! alone make an [`ApprovedChange`]. The caller stages it in the same turn, with no `.await` in between,
//! and answers with [`ApprovedChange::render`] only once [`stored_result`] says that it is stored. The
//! config manager owns a staged change until its completion, so a client that goes away changes
//! nothing: a token whose answer was lost is stored, and has to be replaced.

use core::fmt;
use core::marker::PhantomData;

use config::{Completion, ConfigManager, InputVerifier};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::ApiError;
use crate::installer::{resetting, stage_error};
use crate::lockout::PinMatched;
use crate::pin::ct_eq;
use crate::queue::Slots;
use crate::render::{self, BufferFull, Reply};
use crate::session::{bearer_token, hex_encode};

/// Random bytes in a token.
pub const TOKEN_BYTES: usize = 32;
const TOKEN_LEN: usize = 2 * TOKEN_BYTES;

/// Proof that a request showed the input token in force. It borrows the manager, so nothing can retire
/// the token while it lives, and it cannot leave the lock that holds the manager.
#[derive(Debug)]
pub struct InputAuthorized<'a>(PhantomData<&'a ConfigManager>);

/// The SHA-256 of the token that an `Authorization` holds, computed before the lock of the manager is
/// taken. It proves nothing: [`authorize`] compares it. No `Debug`, as for the verifier.
pub struct ShownToken(Option<[u8; 32]>);

impl ShownToken {
    pub fn new(authorization: Option<&[u8]>) -> Self {
        let token = authorization.and_then(bearer_token).and_then(decode);
        Self(token.map(|bytes| Sha256::digest(bytes).into()))
    }
}

/// The check of a report. One 401 for every refusal: no header, two of them, another
/// scheme, a malformed, replaced or revoked token, an installer session, a unit that is not claimed.
/// It touches neither the sessions nor the lockout, and does not look at a factory reset.
pub fn authorize<'a>(
    config: &'a ConfigManager,
    shown: &ShownToken,
) -> Result<InputAuthorized<'a>, ApiError> {
    let (Some(digest), Some(verifier)) = (&shown.0, config.input_verifier()) else {
        return Err(ApiError::Unauthorized);
    };
    if ct_eq(digest, &verifier.digest) {
        Ok(InputAuthorized(PhantomData))
    } else {
        Err(ApiError::Unauthorized)
    }
}

/// The bytes of exactly 64 lower-case hex digits.
fn decode(hex: &[u8]) -> Option<[u8; TOKEN_BYTES]> {
    let hex: &[u8; TOKEN_LEN] = hex.try_into().ok()?;
    let mut bytes = [0; TOKEN_BYTES];
    for (byte, [high, low]) in bytes.iter_mut().zip(hex.as_chunks().0) {
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Some(bytes)
}

fn digit(hex: u8) -> Option<u8> {
    match hex {
        b'0'..=b'9' => Some(hex - b'0'),
        b'a'..=b'f' => Some(hex - b'a' + 10),
        _ => None,
    }
}

/// A change that a session asks for; made by [`crate::installer_auth`] from the request.
pub(crate) struct TokenChange(Change);

enum Change {
    /// The new token.
    Issue([u8; TOKEN_BYTES]),
    Revoke,
}

impl TokenChange {
    pub(crate) fn issue(random: [u8; TOKEN_BYTES]) -> Self {
        Self(Change::Issue(random))
    }

    pub(crate) fn revoke() -> Self {
        Self(Change::Revoke)
    }

    /// The caller has checked that the session is still live.
    pub(crate) fn approve(self, _matched: PinMatched) -> ApprovedChange {
        ApprovedChange(self.0)
    }
}

/// A change that may be staged now. `Debug` hides the token.
#[must_use = "an approved change does nothing until it is staged"]
pub struct ApprovedChange(Change);

impl fmt::Debug for ApprovedChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Change::Issue(_) => "Issue(<redacted>)",
            Change::Revoke => "Revoke",
        })
    }
}

#[derive(Serialize)]
struct InputTokenDoc<'a> {
    token: &'a str,
}

#[derive(Serialize)]
struct InputTokenStatusDoc {
    configured: bool,
}

impl ApprovedChange {
    /// For the log.
    pub fn action(&self) -> &'static str {
        match self.0 {
            Change::Issue(_) => "issued",
            Change::Revoke => "revoked",
        }
    }

    /// The 200 of the change: the token, this once, or `{"configured":false}`. Rendered before the
    /// change is staged, so that nothing can fail once it is stored.
    pub fn render(&self, buf: &mut [u8]) -> Result<Reply, BufferFull> {
        match &self.0 {
            Change::Issue(bytes) => {
                let hex: [u8; TOKEN_LEN] = hex_encode(bytes);
                // Hex digits only.
                let token = core::str::from_utf8(&hex).unwrap_or_default();
                render::json(200, &InputTokenDoc { token }, buf)
            }
            Change::Revoke => render_status(false, buf),
        }
    }

    /// Hands the change to the manager; its end is [`stored_result`]. Checks what [`change_allowed`]
    /// does again, as it may have changed since: a refusal here leaves the token as it is.
    pub fn stage(self, config: &mut ConfigManager, slots: &Slots) -> Result<(), ApiError> {
        if resetting(config, slots) {
            return Err(ApiError::Busy);
        }
        match self.0 {
            Change::Issue(bytes) => config.stage_input_token(InputVerifier {
                digest: Sha256::digest(bytes).into(),
            }),
            Change::Revoke => config.stage_input_token_revocation(),
        }
        .map_err(stage_error)
    }
}

/// What refuses any change now, whoever asks: 503 `busy` during a factory reset or another change, 409
/// `image_not_confirmed` before the image mark.
pub fn change_allowed(config: &ConfigManager, slots: &Slots) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    config.input_token_stage_allowed().map_err(stage_error)
}

/// The end of a staged change, from the manager's completions; `None` for others. After a revocation
/// that is not stored, no report is accepted until the restart, which brings the token back.
pub fn stored_result(completion: &Completion) -> Option<Result<(), ApiError>> {
    match completion {
        Completion::InputTokenStored => Some(Ok(())),
        Completion::InputTokenRefused => Some(Err(ApiError::StorageError)),
        _ => None,
    }
}

/// `GET installer/input-token`, from `ConfigManager::input_token_configured`.
pub fn render_status(configured: bool, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    render::json(200, &InputTokenStatusDoc { configured }, buf)
}
