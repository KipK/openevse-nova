// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use core::ops::Range;

use embedded_io_async::{Error, Read};

use crate::content_types::ContentType;
use crate::handshake::HandshakeType;
use crate::key_schedule::{RecordKeys, TAG_LEN};
use crate::parse_buffer::ParseBuffer;
use crate::TlsError;

pub(crate) const HEADER_LEN: usize = 5;

/// Receives one record at a time and keeps what is not read of it yet.
///
/// What was received is noted before the next wait, so a read can be dropped at any time and
/// asked for again.
pub(crate) struct RecordReader<'a> {
    buf: &'a mut [u8],
    header: [u8; HEADER_LEN],
    /// Bytes received of the record under way, its header included.
    received: usize,
    /// Where the decrypted bytes not read yet are.
    plaintext: Range<usize>,
}

/// A handshake message.
pub(crate) struct Message<'m> {
    /// All of it, for the transcript.
    pub(crate) raw: &'m [u8],
    /// Without its type and length.
    pub(crate) body: &'m [u8],
}

impl<'a> RecordReader<'a> {
    pub(crate) fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            header: [0; HEADER_LEN],
            received: 0,
            plaintext: 0..0,
        }
    }

    /// Bytes read and not consumed yet.
    pub(crate) fn plaintext(&self) -> &[u8] {
        self.buf.get(self.plaintext.clone()).unwrap_or_default()
    }

    pub(crate) fn consume(&mut self, len: usize) {
        self.plaintext.start = self.plaintext.end.min(self.plaintext.start + len);
    }

    /// Nothing may be left of the last record.
    pub(crate) fn end(&self) -> Result<(), TlsError> {
        if self.plaintext.is_empty() {
            Ok(())
        } else {
            Err(TlsError::UnexpectedMessage)
        }
    }

    /// Receives a whole record at the start of the buffer: its type and its length.
    async fn receive(
        &mut self,
        transport: &mut impl Read,
    ) -> Result<(ContentType, usize), TlsError> {
        loop {
            let [kind, _, _, high, low] = self.header;
            let len = usize::from(u16::from_be_bytes([high, low]));
            let space = match self.received.checked_sub(HEADER_LEN) {
                None => self.header.get_mut(self.received..),
                Some(done) if done == len => {
                    self.received = 0;
                    let kind = ContentType::of(kind).ok_or(TlsError::DecodeError)?;
                    return Ok((kind, len));
                }
                Some(done) => self.buf.get_mut(done..len),
            };
            let space = space.ok_or(TlsError::InsufficientSpace)?;
            match transport.read(space).await {
                Ok(0) => return Err(TlsError::ConnectionCut),
                Ok(read) => self.received += read,
                Err(error) => return Err(TlsError::Io(error.kind())),
            }
        }
    }

    /// The next record in clear: only the first answer of the server is one.
    pub(crate) async fn read_clear(&mut self, transport: &mut impl Read) -> Result<(), TlsError> {
        let (kind, len) = self.receive(transport).await?;
        self.keep(kind, len)?;
        if kind == ContentType::Handshake {
            Ok(())
        } else {
            Err(TlsError::UnexpectedMessage)
        }
    }

    /// The next encrypted record: handshake messages, or application data that may be empty.
    /// `change_cipher` allows one ChangeCipherSpec in clear before it.
    pub(crate) async fn read_encrypted(
        &mut self,
        transport: &mut impl Read,
        keys: &mut RecordKeys,
        change_cipher: &mut bool,
    ) -> Result<ContentType, TlsError> {
        loop {
            let (kind, len) = self.receive(transport).await?;
            let data = self.buf.get_mut(..len).ok_or(TlsError::InsufficientSpace)?;
            match kind {
                ContentType::ApplicationData => {
                    let (kind, len) = decrypt_record(keys, &self.header, data)?;
                    self.keep(kind, len)?;
                    return Ok(kind);
                }
                ContentType::ChangeCipherSpec if *change_cipher && *data == [1] => {
                    *change_cipher = false;
                }
                _ => return Err(TlsError::UnexpectedMessage),
            }
        }
    }

    /// Keeps the first `len` bytes of the buffer to be read. An alert is an error at once.
    fn keep(&mut self, kind: ContentType, len: usize) -> Result<(), TlsError> {
        let data = self.buf.get(..len).ok_or(TlsError::InsufficientSpace)?;
        match (kind, data) {
            (ContentType::Alert, [_, 0]) => Err(TlsError::ConnectionClosed),
            (ContentType::Alert, [_, description]) => Err(TlsError::Alert(*description)),
            (ContentType::Alert, _) | (ContentType::Handshake, []) => Err(TlsError::DecodeError),
            (ContentType::ChangeCipherSpec, _) => Err(TlsError::UnexpectedMessage),
            (ContentType::Handshake | ContentType::ApplicationData, _) => {
                self.plaintext = 0..len;
                Ok(())
            }
        }
    }

    /// Takes the next handshake message out of what was read. It must be of this type.
    pub(crate) fn take_message(
        &mut self,
        expected: HandshakeType,
    ) -> Result<Message<'_>, TlsError> {
        let raw = self.buf.get(self.plaintext.clone()).unwrap_or_default();
        let mut buf = ParseBuffer::new(raw);
        let kind = buf.read_u8()?;
        if kind != expected as u8 {
            // The place of a certificate request is just before the certificate.
            let asked = expected == HandshakeType::Certificate
                && kind == HandshakeType::CertificateRequest as u8;
            return Err(if asked {
                TlsError::ClientCertificateRequested
            } else {
                TlsError::UnexpectedMessage
            });
        }
        let len = buf.read_u24()?;
        let body = buf.slice(len)?;
        let raw = raw.get(..4 + len).ok_or(TlsError::DecodeError)?;
        self.plaintext.start += raw.len();
        Ok(Message { raw, body })
    }

    /// The next message of the handshake, which must be of this type.
    pub(crate) async fn message(
        &mut self,
        transport: &mut impl Read,
        keys: &mut RecordKeys,
        change_cipher: &mut bool,
        expected: HandshakeType,
    ) -> Result<Message<'_>, TlsError> {
        if self.plaintext.is_empty()
            && self.read_encrypted(transport, keys, change_cipher).await? != ContentType::Handshake
        {
            return Err(TlsError::UnexpectedMessage);
        }
        self.take_message(expected)
    }
}

/// Decrypts in place: the type of the content, and its length from the start of `data`.
#[inline(never)]
fn decrypt_record(
    keys: &mut RecordKeys,
    header: &[u8; HEADER_LEN],
    data: &mut [u8],
) -> Result<(ContentType, usize), TlsError> {
    let (content, tag) = data
        .split_last_chunk_mut::<TAG_LEN>()
        .ok_or(TlsError::DecodeError)?;
    keys.decrypt(header, content, tag)?;
    // The type is the last byte that is not padding.
    let end = content.iter().rposition(|byte| *byte != 0);
    end.and_then(|end| Some((ContentType::of(*content.get(end)?)?, end)))
        .ok_or(TlsError::DecodeError)
}
