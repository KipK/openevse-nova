// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use crate::TlsError;

/// Writes at the end of a buffer, within its limits.
pub(crate) struct CryptoBuffer<'b> {
    buf: &'b mut [u8],
    len: usize,
}

impl<'b> CryptoBuffer<'b> {
    pub(crate) fn wrap(buf: &'b mut [u8]) -> Self {
        Self { buf, len: 0 }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn extend_from_slice(&mut self, other: &[u8]) -> Result<(), TlsError> {
        self.buf
            .get_mut(self.len..)
            .and_then(|space| space.get_mut(..other.len()))
            .ok_or(TlsError::InsufficientSpace)?
            .copy_from_slice(other);
        self.len += other.len();
        Ok(())
    }

    pub(crate) fn push(&mut self, byte: u8) -> Result<(), TlsError> {
        self.extend_from_slice(&[byte])
    }

    pub(crate) fn push_u16(&mut self, num: u16) -> Result<(), TlsError> {
        self.extend_from_slice(&num.to_be_bytes())
    }

    /// What `op` writes, after its length on `N` bytes.
    pub(crate) fn with_length<const N: usize>(
        &mut self,
        op: impl FnOnce(&mut Self) -> Result<(), TlsError>,
    ) -> Result<(), TlsError> {
        let start = self.len;
        self.extend_from_slice(&[0; N])?;
        op(self)?;
        let mut left = self.len - start - N;
        for byte in self.buf.iter_mut().skip(start).take(N).rev() {
            *byte = left as u8;
            left >>= 8;
        }
        if left == 0 {
            Ok(())
        } else {
            Err(TlsError::InsufficientSpace)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths() {
        let mut bytes = [0xff; 10];
        let mut buf = CryptoBuffer::wrap(&mut bytes);
        buf.with_length::<3>(|buf| buf.with_length::<2>(|buf| buf.push_u16(0x0102)))
            .unwrap();
        assert_eq!(buf.len(), 7);
        assert_eq!(
            buf.extend_from_slice(&[0; 4]),
            Err(TlsError::InsufficientSpace)
        );
        assert_eq!(buf.extend_from_slice(&[9; 3]), Ok(()));
        assert_eq!(bytes, [0, 0, 4, 0, 2, 1, 2, 9, 9, 9]);
    }

    #[test]
    fn a_length_that_does_not_fit() {
        let mut bytes = [0; 300];
        let mut buf = CryptoBuffer::wrap(&mut bytes);
        let result = buf.with_length::<1>(|buf| buf.extend_from_slice(&[0; 256]));
        assert_eq!(result, Err(TlsError::InsufficientSpace));
    }
}
