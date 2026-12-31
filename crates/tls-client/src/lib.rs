//! Nova's TLS client (change `m6-tls-client`): TLS 1.3, `TLS_AES_128_GCM_SHA256`, key exchange on
//! P-256, and the verification of the server.
//!
//! ```text
//! let mut verifier = Verifier::new(host, trust)?;
//! let mut connection = TlsConnection::new(socket, &mut reception, &mut emission);
//! connection.open(&mut verifier, now_s, fill_random).await?;
//! ```
//!
//! # Origin
//!
//! The protocol is a reduced and changed copy of `embedded-tls` 0.19.0
//! (<https://github.com/drogue-iot/embedded-tls>, Apache-2.0, text in `LICENSE-APACHE`). Each
//! file that comes from it says so on its first line; files, types and functions keep their names
//! where they still do the same thing, so that a later fix can be compared. `verifier.rs` is
//! Nova's own.
//!
//! **Removed**: the blocking API, the split into a reader and a writer, shared keys and early
//! data, client certificates, the verifiers, the other cipher suites, curves, signatures and
//! extensions, the sending of alerts (the connection is closed instead), the cipher suite as a
//! type parameter, `heapless`, `defmt` and the traces.
//!
//! **Changed** (design D1, facts A8, A15 and A20 to A22):
//! - the messages of the server are asked for one after the other ([`connection`]): one that is
//!   missing, repeated, out of order or not known cannot be taken for another. Each fills its
//!   stated length, and nothing follows ServerHello or Finished in their record;
//! - ServerHello must choose what was offered: version, cipher suite, curve, no compression;
//! - after ServerHello a record in clear is an error, except one ChangeCipherSpec before the
//!   end of the handshake;
//! - a record without a content type, an unknown message, a counter at its end are errors and
//!   not panics;
//! - extensions that were not asked for are refused;
//! - the first error ends the connection for good, and its keys are dropped;
//! - no call loses or repeats bytes when it is dropped (see [`TlsConnection`]). In the original,
//!   a write dropped half-way made the next record use the same nonce again;
//! - the verifier is asynchronous, and the connection opens only if it says that the server is
//!   proven;
//! - each connection draws its random numbers itself, and stops there if the generator is not
//!   ready;
//! - the state of an open connection holds the keys of the records and nothing else.
//!
//! **Not supported**, as in the original: a handshake message split over several records (A8), a
//! key update (A12), a second ClientHello, a server that asks for a client certificate, even as
//! an option.

// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

mod asynch;
mod authorities;
mod buffer;
mod connection;
mod content_types;
mod handshake;
mod key_schedule;
mod parse_buffer;
mod record_reader;
mod verifier;
mod write_buffer;

pub use asynch::TlsConnection;
pub use authorities::LETS_ENCRYPT;
pub use pki_types::TrustAnchor;
pub use verifier::{authority, CertificateError, Trust, Verifier};

/// Why a connection did not open, or ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsError {
    /// The certificate of the server is refused.
    Certificate(CertificateError),
    /// The dates of a certificate cannot be checked without the time.
    ClockNotSet,
    /// The host is neither a name nor an address that a certificate can hold.
    InvalidHost,
    /// The generator is not ready, or gave numbers that cannot be used. Nothing was sent.
    Random,
    /// The server asks for a client certificate, which Nova does not have.
    ClientCertificateRequested,
    /// The server refused with this alert (RFC 8446, section 6).
    Alert(u8),
    /// A message or a record that has no place here, in clear ones included.
    UnexpectedMessage,
    /// A message or a record that is not well formed.
    DecodeError,
    /// The server chose something that was not offered.
    IllegalParameter,
    /// A record that cannot be decrypted.
    BadRecordMac,
    /// The server did not prove that it holds the key of its certificate, or its end of
    /// handshake is wrong.
    InvalidSignature,
    /// A record or a message larger than the buffer.
    InsufficientSpace,
    /// The server closed the connection in order.
    ConnectionClosed,
    /// The transport ended without a TLS close.
    ConnectionCut,
    /// The connection was never opened, or ended before this call.
    NotOpen,
    /// The transport failed.
    Io(embedded_io_async::ErrorKind),
    /// A cryptographic function refused its input: a fault of this crate.
    Internal,
}

impl core::fmt::Display for TlsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl core::error::Error for TlsError {}

impl embedded_io_async::Error for TlsError {
    fn kind(&self) -> embedded_io_async::ErrorKind {
        match self {
            Self::Io(kind) => *kind,
            _ => embedded_io_async::ErrorKind::Other,
        }
    }
}

/// Lets the other tasks run once.
async fn yield_now() {
    let mut yielded = false;
    core::future::poll_fn(|context| {
        if yielded {
            return core::task::Poll::Ready(());
        }
        yielded = true;
        context.waker().wake_by_ref();
        core::task::Poll::Pending
    })
    .await;
}
