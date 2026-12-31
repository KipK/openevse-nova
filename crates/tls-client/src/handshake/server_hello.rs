// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use super::{extension_type, LEGACY_VERSION, SECP256R1, TLS13, TLS_AES_128_GCM_SHA256};
use crate::parse_buffer::ParseBuffer;
use crate::TlsError;

pub(crate) struct ServerHello<'a> {
    /// The server's point of P-256, not checked yet.
    pub(crate) key_share: &'a [u8],
}

impl<'a> ServerHello<'a> {
    /// A HelloRetryRequest is a ServerHello without a key: refused, there is no other curve to
    /// try.
    pub(crate) fn parse(body: &'a [u8]) -> Result<Self, TlsError> {
        let mut buf = ParseBuffer::new(body);
        let version = buf.read_u16()?;
        let _random = buf.slice(32)?;
        // Nova's empty session identifier, sent back.
        let session_id = buf.read_u8()?;
        let cipher_suite = buf.read_u16()?;
        let compression = buf.read_u8()?;
        if (version, session_id, cipher_suite, compression)
            != (LEGACY_VERSION, 0, TLS_AES_128_GCM_SHA256, 0)
        {
            return Err(TlsError::IllegalParameter);
        }

        let mut extensions = ParseBuffer::new(buf.slice_u16()?);
        buf.end()?;
        let (mut version, mut key_share) = (None, None);
        while !extensions.is_empty() {
            let (extension_type, data) = extensions.extension()?;
            let mut data = ParseBuffer::new(data);
            match extension_type {
                extension_type::SUPPORTED_VERSIONS if version.is_none() => {
                    version = Some(data.read_u16()?);
                }
                extension_type::KEY_SHARE if key_share.is_none() => {
                    if data.read_u16()? != SECP256R1 {
                        return Err(TlsError::IllegalParameter);
                    }
                    key_share = Some(data.slice_u16()?);
                }
                _ => return Err(TlsError::IllegalParameter),
            }
            data.end()?;
        }
        match (version, key_share) {
            (Some(TLS13), Some(key_share)) => Ok(Self { key_share }),
            _ => Err(TlsError::IllegalParameter),
        }
    }
}
