// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use super::{extension_type, HandshakeType, LEGACY_VERSION};
use super::{SECP256R1, TLS13, TLS_AES_128_GCM_SHA256};
use crate::buffer::CryptoBuffer;
use crate::TlsError;

/// The signatures accepted as the proof of the server's key, and no other.
const PROOF_SCHEMES: [u16; 3] = [
    0x0403, // ecdsa_secp256r1_sha256
    0x0804, // rsa_pss_rsae_sha256
    0x0503, // ecdsa_secp384r1_sha384
];
/// The signatures accepted in certificates. There is no code for P-384 with SHA-256 or P-256 with
/// SHA-384, which are accepted too: servers compare the hash and the kind of key, not the curve.
const CERTIFICATE_SCHEMES: [u16; 6] = [
    0x0403, // ecdsa_secp256r1_sha256
    0x0503, // ecdsa_secp384r1_sha384
    0x0804, // rsa_pss_rsae_sha256
    0x0401, // rsa_pkcs1_sha256
    0x0501, // rsa_pkcs1_sha384
    0x0601, // rsa_pkcs1_sha512
];

pub(crate) struct ClientHello<'a> {
    /// None when the host is an address: RFC 6066 gives no way to write it.
    pub(crate) server_name: Option<&'a str>,
    /// Whether to limit the signatures of the certificates to the ones Nova can check.
    pub(crate) limit_certificates: bool,
    pub(crate) random: &'a [u8; 32],
    /// An uncompressed point of P-256.
    pub(crate) public_key: &'a [u8],
}

impl ClientHello<'_> {
    pub(crate) fn encode(&self, buf: &mut CryptoBuffer<'_>) -> Result<(), TlsError> {
        buf.push(HandshakeType::ClientHello as u8)?;
        buf.with_length::<3>(|buf| {
            buf.push_u16(LEGACY_VERSION)?;
            buf.extend_from_slice(self.random)?;
            // No session identifier.
            buf.push(0)?;
            buf.push_u16(2)?;
            buf.push_u16(TLS_AES_128_GCM_SHA256)?;
            // No compression, the only method.
            buf.extend_from_slice(&[1, 0])?;
            buf.with_length::<2>(|buf| self.encode_extensions(buf))
        })
    }

    fn encode_extensions(&self, buf: &mut CryptoBuffer<'_>) -> Result<(), TlsError> {
        encode_extension(buf, extension_type::SUPPORTED_VERSIONS, |buf| {
            buf.with_length::<1>(|buf| buf.push_u16(TLS13))
        })?;
        encode_schemes(buf, extension_type::SIGNATURE_ALGORITHMS, &PROOF_SCHEMES)?;
        if self.limit_certificates {
            encode_schemes(
                buf,
                extension_type::SIGNATURE_ALGORITHMS_CERT,
                &CERTIFICATE_SCHEMES,
            )?;
        }
        encode_extension(buf, extension_type::SUPPORTED_GROUPS, |buf| {
            buf.with_length::<2>(|buf| buf.push_u16(SECP256R1))
        })?;
        encode_extension(buf, extension_type::KEY_SHARE, |buf| {
            buf.with_length::<2>(|buf| {
                buf.push_u16(SECP256R1)?;
                buf.with_length::<2>(|buf| buf.extend_from_slice(self.public_key))
            })
        })?;
        if let Some(name) = self.server_name {
            encode_extension(buf, extension_type::SERVER_NAME, |buf| {
                buf.with_length::<2>(|buf| {
                    buf.push(0)?; // host_name
                    buf.with_length::<2>(|buf| buf.extend_from_slice(name.as_bytes()))
                })
            })?;
        }
        Ok(())
    }
}

fn encode_schemes(
    buf: &mut CryptoBuffer<'_>,
    extension_type: u16,
    schemes: &[u16],
) -> Result<(), TlsError> {
    encode_extension(buf, extension_type, |buf| {
        buf.with_length::<2>(|buf| schemes.iter().try_for_each(|scheme| buf.push_u16(*scheme)))
    })
}

fn encode_extension(
    buf: &mut CryptoBuffer<'_>,
    extension_type: u16,
    data: impl FnOnce(&mut CryptoBuffer<'_>) -> Result<(), TlsError>,
) -> Result<(), TlsError> {
    buf.push_u16(extension_type)?;
    buf.with_length::<2>(data)
}
