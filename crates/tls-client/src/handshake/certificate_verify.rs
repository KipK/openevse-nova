// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use crate::parse_buffer::ParseBuffer;
use crate::TlsError;

pub(crate) struct CertificateVerifyRef<'a> {
    pub(crate) signature_scheme: u16,
    pub(crate) signature: &'a [u8],
}

impl<'a> CertificateVerifyRef<'a> {
    pub(crate) fn parse(body: &'a [u8]) -> Result<Self, TlsError> {
        let mut buf = ParseBuffer::new(body);
        let signature_scheme = buf.read_u16()?;
        let signature = buf.slice_u16()?;
        buf.end()?;
        Ok(Self {
            signature_scheme,
            signature,
        })
    }
}
