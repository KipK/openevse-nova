//! Nova's TLS client (change `m6-tls-client`): TLS 1.3, `TLS_AES_128_GCM_SHA256`, key exchange on
//! P-256, and the verification of the server.
//!
//! ```text
//! let mut verifier = Verifier::new(host, trust)?;
//! let mut connection = TlsConnection::new(socket, &mut reception, &mut emission);
//! connection.open(&mut verifier, now_s, fill_random).await?;
//! ```
//!
//! The protocol is `embedded-tls` 0.19.0, unchanged. The verifier is Nova's, and [`TlsConnection`]
//! carries no data unless that verifier accepted the server: the library alone opens a connection
//! with a server that sends no certificate.
//!
//! # What the library does not do
//!
//! Kept until its next version (design D1, upstream issue #243):
//! - **two panics** can be reached from the network: an encrypted record with nothing in it, from
//!   anyone who answers the handshake, and a handshake message that is not a ticket in an open
//!   session, which anyone on the path can inject in clear;
//! - a `close_notify` in clear is believed, and a ticket in clear is ignored;
//! - the order of the server's messages is not enforced: the verifier only takes one certificate,
//!   then its proof;
//! - a handshake message split over several records, a key update and a second ClientHello are
//!   not supported;
//! - the version, the cipher and the session that the ServerHello names are not checked against what
//!   was offered: the client goes on with its own, and the server still has to prove its key;
//! - a server that asks for a client certificate gets an empty one, and may refuse later;
//! - its list of offered signatures cannot be narrowed to what the verifier takes;
//! - its errors say little: most refusals of the protocol are [`TlsError::Protocol`].

// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

mod authorities;
mod connection;
mod verifier;

pub use authorities::LETS_ENCRYPT;
pub use connection::TlsConnection;
pub use pki_types::TrustAnchor;
pub use verifier::{authority, usable_certificate, CertificateError, Trust, Verifier};

/// Why a connection did not open, or ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsError {
    /// The certificate of the server is refused.
    Certificate(CertificateError),
    /// The dates of a certificate cannot be checked without the time.
    ClockNotSet,
    /// The host is neither a name nor an address that a certificate can hold.
    InvalidHost,
    /// The generator is not ready, or gave numbers that cannot be used. No data was sent.
    Random,
    /// The server answered the first message with this alert (RFC 8446, section 6).
    Alert(u8),
    /// The server said something that is refused: not well formed, or out of place.
    Protocol,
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
