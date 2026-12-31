// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

pub(crate) mod certificate;
pub(crate) mod certificate_verify;
pub(crate) mod client_hello;
pub(crate) mod encrypted_extensions;
pub(crate) mod server_hello;

pub(crate) const LEGACY_VERSION: u16 = 0x0303;
pub(crate) const TLS13: u16 = 0x0304;
pub(crate) const TLS_AES_128_GCM_SHA256: u16 = 0x1301;
pub(crate) const SECP256R1: u16 = 0x0017;

/// The extensions that Nova sends or takes (RFC 8446, section 4.2).
pub(crate) mod extension_type {
    pub(crate) const SERVER_NAME: u16 = 0;
    pub(crate) const SUPPORTED_GROUPS: u16 = 10;
    pub(crate) const SIGNATURE_ALGORITHMS: u16 = 13;
    pub(crate) const SUPPORTED_VERSIONS: u16 = 43;
    pub(crate) const SIGNATURE_ALGORITHMS_CERT: u16 = 50;
    pub(crate) const KEY_SHARE: u16 = 51;
}

/// The messages that Nova sends or takes, and CertificateRequest, which has an error of its own.
/// Any other, KeyUpdate included, ends the connection as unexpected.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum HandshakeType {
    ClientHello = 1,
    ServerHello = 2,
    NewSessionTicket = 4,
    EncryptedExtensions = 8,
    Certificate = 11,
    CertificateRequest = 13,
    CertificateVerify = 15,
    Finished = 20,
}
