// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use super::extension_type;
use crate::parse_buffer::ParseBuffer;
use crate::TlsError;

/// Nothing in this message is of use to Nova. An answer to what Nova did not ask for, early data
/// or another form of certificate for instance, is refused.
pub(crate) fn parse(body: &[u8]) -> Result<(), TlsError> {
    let mut buf = ParseBuffer::new(body);
    let mut extensions = ParseBuffer::new(buf.slice_u16()?);
    buf.end()?;
    while !extensions.is_empty() {
        match extensions.extension()? {
            (extension_type::SERVER_NAME | extension_type::SUPPORTED_GROUPS, _) => {}
            _ => return Err(TlsError::IllegalParameter),
        }
    }
    Ok(())
}
