// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use crate::parse_buffer::ParseBuffer;
use crate::verifier::CertificateError;
use crate::TlsError;

/// Intermediate authorities that a server may send after its own certificate.
pub(crate) const MAX_INTERMEDIATES: usize = 4;

/// The certificates of the server, where they were received.
pub(crate) struct CertificateRef<'a> {
    /// The server's own.
    pub(crate) server: &'a [u8],
    /// What it sent after it; empty slices fill the end.
    pub(crate) intermediates: [&'a [u8]; MAX_INTERMEDIATES],
}

impl<'a> CertificateRef<'a> {
    pub(crate) fn parse(body: &'a [u8]) -> Result<Self, TlsError> {
        let mut buf = ParseBuffer::new(body);
        // The context answers a request that Nova never makes.
        if buf.read_u8()? != 0 {
            return Err(TlsError::IllegalParameter);
        }
        let len = buf.read_u24()?;
        let mut entries = ParseBuffer::new(buf.slice(len)?);
        buf.end()?;

        // An empty list is a server without a certificate: refused by this first read.
        let server = parse_entry(&mut entries)?;
        let mut intermediates: [&[u8]; MAX_INTERMEDIATES] = [&[]; MAX_INTERMEDIATES];
        for intermediate in &mut intermediates {
            if entries.is_empty() {
                break;
            }
            *intermediate = parse_entry(&mut entries)?;
        }
        if !entries.is_empty() {
            return Err(TlsError::Certificate(CertificateError::ChainTooLong));
        }
        Ok(Self {
            server,
            intermediates,
        })
    }
}

fn parse_entry<'a>(entries: &mut ParseBuffer<'a>) -> Result<&'a [u8], TlsError> {
    let len = entries.read_u24()?;
    let certificate = entries.slice(len)?;
    if certificate.is_empty() {
        return Err(TlsError::DecodeError);
    }
    // Nova asks for no extension here.
    if !entries.slice_u16()?.is_empty() {
        return Err(TlsError::IllegalParameter);
    }
    Ok(certificate)
}
