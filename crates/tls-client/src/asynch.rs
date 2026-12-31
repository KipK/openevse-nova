// From embedded-tls 0.19.0 (Apache-2.0), changed: see the crate's documentation.

use embedded_io_async::{Error, ErrorType, Read, Write};

use crate::connection::{handshake, Keys};
use crate::content_types::ContentType;
use crate::handshake::HandshakeType;
use crate::record_reader::RecordReader;
use crate::verifier::Verifier;
use crate::write_buffer::WriteBuffer;
use crate::TlsError;

/// A TLS connection over `Socket`.
///
/// # What may be dropped
///
/// If the socket allows it for its own `read`, `write` and `flush` (a `TcpSocket` of embassy-net
/// does):
/// - [`read`](Self::read), [`write`](Self::write) and [`flush`](Self::flush) can be dropped at
///   any time, in a `select` for instance, and called again: no byte is lost or sent twice. Bytes
///   that `write` did not return as taken were not taken;
/// - [`open`](Self::open) and [`close`](Self::close) dropped before their end leave a connection
///   that is over: every later call returns [`TlsError::NotOpen`]. The socket must be aborted.
///
/// # Errors
///
/// The first error of any call ends the connection, and the next calls return
/// [`TlsError::NotOpen`]. The end of the stream is always an error: [`TlsError::ConnectionClosed`]
/// when the server closed in order, [`TlsError::ConnectionCut`] when the socket ended without it.
pub struct TlsConnection<'a, Socket> {
    delegate: Socket,
    state: State,
    record_reader: RecordReader<'a>,
    record_write_buf: WriteBuffer<'a>,
}

enum State {
    New,
    Open(Keys),
    Over,
}

impl<'a, Socket: Read + Write> TlsConnection<'a, Socket> {
    /// `record_read_buf` bounds the records and the handshake messages that can be received.
    /// `record_write_buf` holds one record to send, 22 bytes of it being used by TLS; the first
    /// message needs about 190 bytes and the name of the server.
    pub fn new(
        delegate: Socket,
        record_read_buf: &'a mut [u8],
        record_write_buf: &'a mut [u8],
    ) -> Self {
        Self {
            delegate,
            state: State::New,
            record_reader: RecordReader::new(record_read_buf),
            record_write_buf: WriteBuffer::new(record_write_buf),
        }
    }

    /// Does the handshake, once. Without an error, the server is the one `verifier` asks for.
    ///
    /// `now_s` is the time in seconds since 1970, `None` while the clock is not set.
    /// `fill_random` is called once, before anything is sent: it fills the bytes from a generator
    /// that cannot be guessed, or returns `false` if there is none yet. The same bytes given twice
    /// would let someone replay the answers of an earlier connection.
    ///
    /// There is no time limit here: the caller sets one and drops the call.
    pub async fn open(
        &mut self,
        verifier: &mut Verifier<'_>,
        now_s: Option<u64>,
        fill_random: fn(&mut [u8; 64]) -> bool,
    ) -> Result<(), TlsError> {
        let State::New = core::mem::replace(&mut self.state, State::Over) else {
            return Err(TlsError::NotOpen);
        };
        let keys = handshake(
            &mut self.delegate,
            &mut self.record_reader,
            &mut self.record_write_buf,
            verifier,
            now_s,
            fill_random,
        )
        .await?;
        self.state = State::Open(keys);
        Ok(())
    }

    /// Reads at least one byte, unless `buf` is empty.
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize, TlsError> {
        if buf.is_empty() {
            return Ok(0);
        }
        let result = self.read_application_data().await;
        self.over_on_error(result)?;
        let data = self.record_reader.plaintext();
        let len = data.len().min(buf.len());
        for (to, from) in buf.iter_mut().zip(data) {
            *to = *from;
        }
        self.record_reader.consume(len);
        Ok(len)
    }

    async fn read_application_data(&mut self) -> Result<(), TlsError> {
        let State::Open(keys) = &mut self.state else {
            return Err(TlsError::NotOpen);
        };
        let reader = &mut self.record_reader;
        while reader.plaintext().is_empty() {
            let kind = reader
                .read_encrypted(&mut self.delegate, &mut keys.read, &mut false)
                .await?;
            if kind == ContentType::Handshake {
                // Tickets have no use here; no other message has its place.
                while !reader.plaintext().is_empty() {
                    reader.take_message(HandshakeType::NewSessionTicket)?;
                }
            }
        }
        Ok(())
    }

    /// Takes at least one byte of `buf`, unless it is empty, and returns how many. They are sent
    /// when the buffer is full and more comes, or by [`flush`](Self::flush).
    pub async fn write(&mut self, buf: &[u8]) -> Result<usize, TlsError> {
        if !buf.is_empty() && self.record_write_buf.space() == 0 {
            self.send().await?;
        }
        let State::Open(_) = self.state else {
            return Err(TlsError::NotOpen);
        };
        Ok(self.record_write_buf.append(buf))
    }

    /// Sends all that was written, and flushes the socket.
    pub async fn flush(&mut self) -> Result<(), TlsError> {
        self.send().await?;
        let result = self.delegate.flush().await;
        self.over_on_error(result.map_err(|error| TlsError::Io(error.kind())))
    }

    async fn send(&mut self) -> Result<(), TlsError> {
        let State::Open(keys) = &mut self.state else {
            return Err(TlsError::NotOpen);
        };
        let writer = &mut self.record_write_buf;
        // Nothing waits while a closed record is under way.
        let result = match writer.close_record(&mut keys.write, ContentType::ApplicationData) {
            Ok(()) => writer.send(&mut self.delegate).await,
            Err(error) => Err(error),
        };
        self.over_on_error(result)
    }

    /// Sends all that was written, then the notice that nothing follows.
    pub async fn close(&mut self) -> Result<(), TlsError> {
        // Over from here on, so that a call dropped at any wait leaves it so.
        let State::Open(mut keys) = core::mem::replace(&mut self.state, State::Over) else {
            return Err(TlsError::NotOpen);
        };
        let writer = &mut self.record_write_buf;
        writer.close_record(&mut keys.write, ContentType::ApplicationData)?;
        writer.send(&mut self.delegate).await?;
        writer.append(&[1, 0]); // warning, close_notify
        writer.close_record(&mut keys.write, ContentType::Alert)?;
        writer.send(&mut self.delegate).await?;
        self.delegate
            .flush()
            .await
            .map_err(|error| TlsError::Io(error.kind()))
    }

    /// The first error drops the keys.
    fn over_on_error(&mut self, result: Result<(), TlsError>) -> Result<(), TlsError> {
        if result.is_err() {
            self.state = State::Over;
        }
        result
    }
}

impl<Socket: Read + Write> ErrorType for TlsConnection<'_, Socket> {
    type Error = TlsError;
}

impl<Socket: Read + Write> Read for TlsConnection<'_, Socket> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, TlsError> {
        TlsConnection::read(self, buf).await
    }
}

impl<Socket: Read + Write> Write for TlsConnection<'_, Socket> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, TlsError> {
        TlsConnection::write(self, buf).await
    }

    async fn flush(&mut self) -> Result<(), TlsError> {
        TlsConnection::flush(self).await
    }
}
