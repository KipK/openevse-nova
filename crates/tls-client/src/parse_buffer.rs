// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use crate::TlsError;

/// Reads from the front of received bytes, within their limits.
pub(crate) struct ParseBuffer<'b> {
    buffer: &'b [u8],
}

impl<'b> ParseBuffer<'b> {
    pub(crate) fn new(buffer: &'b [u8]) -> Self {
        Self { buffer }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// Nothing may be left.
    pub(crate) fn end(&self) -> Result<(), TlsError> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(TlsError::DecodeError)
        }
    }

    pub(crate) fn slice(&mut self, len: usize) -> Result<&'b [u8], TlsError> {
        let (slice, rest) = self
            .buffer
            .split_at_checked(len)
            .ok_or(TlsError::DecodeError)?;
        self.buffer = rest;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], TlsError> {
        let (array, rest) = self
            .buffer
            .split_first_chunk::<N>()
            .ok_or(TlsError::DecodeError)?;
        self.buffer = rest;
        Ok(*array)
    }

    pub(crate) fn read_u8(&mut self) -> Result<u8, TlsError> {
        self.array::<1>().map(|[byte]| byte)
    }

    pub(crate) fn read_u16(&mut self) -> Result<u16, TlsError> {
        self.array().map(u16::from_be_bytes)
    }

    pub(crate) fn read_u24(&mut self) -> Result<usize, TlsError> {
        self.array()
            .map(|[a, b, c]| usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c))
    }

    /// A list or a value after its length on two bytes.
    pub(crate) fn slice_u16(&mut self) -> Result<&'b [u8], TlsError> {
        let len = self.read_u16()?;
        self.slice(len.into())
    }

    /// The next extension of a list: its type and its data.
    pub(crate) fn extension(&mut self) -> Result<(u16, &'b [u8]), TlsError> {
        Ok((self.read_u16()?, self.slice_u16()?))
    }
}
