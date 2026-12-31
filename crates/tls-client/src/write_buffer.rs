// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use core::ops::Range;

use embedded_io_async::{Error, Write};

use crate::buffer::CryptoBuffer;
use crate::content_types::ContentType;
use crate::key_schedule::{RecordKeys, TAG_LEN};
use crate::record_reader::HEADER_LEN;
use crate::TlsError;

/// What a record takes besides its content: header, type of the content, tag.
const TLS_RECORD_OVERHEAD: usize = HEADER_LEN + 1 + TAG_LEN;
/// The largest content of a record.
const MAX_CONTENT: usize = 1 << 14;

/// Holds one record, first being filled, then being sent.
///
/// A record is closed (encrypted under its own nonce) once, and how much of it was sent is noted
/// before the next wait: a send can be dropped at any time and goes on where it was.
pub(crate) struct WriteBuffer<'a> {
    buffer: &'a mut [u8],
    /// Bytes of content waiting to be encrypted, after the room for the header.
    pos: usize,
    /// What is left to send of the closed record. Nothing can be added meanwhile.
    closed: Range<usize>,
}

impl<'a> WriteBuffer<'a> {
    pub(crate) fn new(buffer: &'a mut [u8]) -> Self {
        Self {
            buffer,
            pos: 0,
            closed: 0..0,
        }
    }

    /// Room for content in the record being filled.
    pub(crate) fn space(&self) -> usize {
        if !self.closed.is_empty() {
            return 0;
        }
        self.buffer
            .len()
            .saturating_sub(TLS_RECORD_OVERHEAD)
            .min(MAX_CONTENT)
            .saturating_sub(self.pos)
    }

    /// Takes what fits, and returns how much that is.
    pub(crate) fn append(&mut self, data: &[u8]) -> usize {
        let len = data.len().min(self.space());
        let start = HEADER_LEN + self.pos;
        if let (Some(to), Some(from)) = (self.buffer.get_mut(start..start + len), data.get(..len)) {
            to.copy_from_slice(from);
            self.pos += len;
        }
        len
    }

    /// Encrypts what waits as one record, if anything does.
    #[inline(never)]
    pub(crate) fn close_record(
        &mut self,
        keys: &mut RecordKeys,
        kind: ContentType,
    ) -> Result<(), TlsError> {
        if self.pos == 0 {
            return Ok(());
        }
        let len = self.pos + 1 + TAG_LEN;
        let (header, data) = self
            .buffer
            .get_mut(..HEADER_LEN + len)
            .and_then(|record| record.split_first_chunk_mut::<HEADER_LEN>())
            .ok_or(TlsError::InsufficientSpace)?;
        *header = record_header(ContentType::ApplicationData, 0x03, len);
        let (content, tag) = data
            .split_last_chunk_mut::<TAG_LEN>()
            .ok_or(TlsError::InsufficientSpace)?;
        if let Some(last) = content.last_mut() {
            *last = kind as u8;
        }
        *tag = keys.encrypt(header, content)?;
        self.pos = 0;
        self.closed = 0..HEADER_LEN + len;
        Ok(())
    }

    /// Closes a handshake message as a record in clear, and returns it for the transcript.
    pub(crate) fn write_clear(
        &mut self,
        op: impl FnOnce(&mut CryptoBuffer<'_>) -> Result<(), TlsError>,
    ) -> Result<&[u8], TlsError> {
        let (header, data) = self
            .buffer
            .split_first_chunk_mut::<HEADER_LEN>()
            .ok_or(TlsError::InsufficientSpace)?;
        let mut buf = CryptoBuffer::wrap(data);
        op(&mut buf)?;
        let len = buf.len();
        // The first ClientHello names version 1.0 (RFC 8446, section 5.1).
        *header = record_header(ContentType::Handshake, 0x01, len);
        self.closed = 0..HEADER_LEN + len;
        self.buffer
            .get(HEADER_LEN..HEADER_LEN + len)
            .ok_or(TlsError::InsufficientSpace)
    }

    /// Sends what is left of the closed record.
    pub(crate) async fn send(&mut self, transport: &mut impl Write) -> Result<(), TlsError> {
        while !self.closed.is_empty() {
            let left = self.buffer.get(self.closed.clone()).unwrap_or_default();
            match transport.write(left).await {
                Ok(0) => return Err(TlsError::ConnectionCut),
                Ok(sent) => self.closed.start += sent,
                Err(error) => return Err(TlsError::Io(error.kind())),
            }
        }
        Ok(())
    }
}

fn record_header(kind: ContentType, minor: u8, len: usize) -> [u8; HEADER_LEN] {
    let [high, low] = (len as u16).to_be_bytes();
    [kind as u8, 0x03, minor, high, low]
}
