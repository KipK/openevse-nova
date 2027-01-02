//! `embedded-tls` behind a gate: data passes only after the verifier accepted the server.

use embassy_futures::yield_now;
use embedded_io_async::{ErrorType, Read, Write};
use embedded_tls::{Aes128GcmSha256, MaxFragmentLength, TlsConfig, TlsContext};
use p256::SecretKey;

use crate::verifier::Verifier;
use crate::TlsError;

/// A TLS connection over `Socket`.
///
/// # Dropped calls
///
/// A [`read`](Self::read), [`write`](Self::write) or [`flush`](Self::flush) may be dropped before its
/// end, in a `select` for instance: what it had received or sent is kept, and the next call goes on
/// from there. A dropped `read` gave nothing, a dropped `write` took nothing. This asks the same of the
/// socket, call by call.
///
/// A connection whose [`open`](Self::open) was dropped is over: every later call returns
/// [`TlsError::NotOpen`], and the socket must be aborted.
///
/// # Time
///
/// No call has a time limit of its own, [`close`](Self::close) included: a server that no longer
/// answers can hold any of them. The caller sets one, and drops the call.
///
/// # Errors
///
/// The first error of any call ends the connection, as a dropped `open` does. The end of the stream is
/// always an error: [`TlsError::ConnectionClosed`] when the server closed in order,
/// [`TlsError::ConnectionCut`] when the socket ended without it.
pub struct TlsConnection<'a, Socket: Read + Write + 'a> {
    library: embedded_tls::TlsConnection<'a, Sharing<Socket>, Aes128GcmSha256>,
    state: State,
    small_records: bool,
}

/// The library is only asked for data in `Open`, which only [`TlsConnection::open`] sets.
#[derive(PartialEq, Eq)]
enum State {
    New,
    Open,
    Over,
}

impl<'a, Socket: Read + Write + 'a> TlsConnection<'a, Socket> {
    /// `record_read_buf` bounds the records and the handshake messages that can be received.
    /// `record_write_buf` holds one record to send, up to 128 bytes of it being kept by TLS; the
    /// first message needs about 200 bytes and the name of the server.
    ///
    /// Without room for the first message, [`open`](Self::open) fails. The library also panics, in
    /// a debug build, with a `record_write_buf` of 128 bytes or less.
    pub fn new(
        socket: Socket,
        record_read_buf: &'a mut [u8],
        record_write_buf: &'a mut [u8],
    ) -> Self {
        Self {
            library: embedded_tls::TlsConnection::new(
                Sharing::new(socket),
                record_read_buf,
                record_write_buf,
            ),
            state: State::New,
            small_records: false,
        }
    }

    /// Before [`open`](Self::open): asks the server for records of 4,096 bytes of data at most (RFC
    /// 6066, section 4). It may ignore it. One that obeys also splits a certificate message above that
    /// size, and then the connection does not open.
    pub fn ask_small_records(&mut self) {
        self.small_records = true;
    }

    /// Does the handshake, once. Without an error, the server is the one `verifier` asks for.
    ///
    /// `now_s` is the time in seconds since 1970, `None` while the clock is not set.
    /// `fill_random` is called once, before anything is sent: it fills the bytes from a generator
    /// that cannot be guessed, or returns `false` if there is none yet. The same bytes given twice
    /// would let someone replay the answers of an earlier connection.
    pub async fn open(
        &mut self,
        verifier: &mut Verifier<'_>,
        now_s: Option<u64>,
        fill_random: fn(&mut [u8; 64]) -> bool,
    ) -> Result<(), TlsError> {
        if self.state != State::New {
            return Err(TlsError::NotOpen);
        }
        self.state = State::Over;
        verifier.start(now_s)?;
        let random = draw(fill_random).ok_or(TlsError::Random)?;
        let mut config = TlsConfig::new();
        if let Some(name) = verifier.server_name() {
            config = config.with_server_name(name);
        }
        if self.small_records {
            config = config.with_max_fragment_length(MaxFragmentLength::Bits12);
        }
        let context = TlsContext::new(&config, &mut *verifier);
        // Taken by the first poll of `open`: no wait may come between the two.
        tls_drivers::give_random(random);
        let opened = self.library.open(context).await;
        if let Some(refusal) = verifier.refusal() {
            return Err(refusal);
        }
        if tls_drivers::take_overdrawn() {
            return Err(TlsError::Random);
        }
        opened.map_err(translate)?;
        // The library refuses a server without a certificate or a proof. Checked here as well: the
        // password goes to whoever passes.
        if !verifier.is_proven() {
            return Err(TlsError::InvalidSignature);
        }
        self.state = State::Open;
        Ok(())
    }

    /// Reads at least one byte, unless `buf` is empty.
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize, TlsError> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.check_open()?;
        let result = self.library.read(buf).await;
        self.finish(result)
    }

    /// Takes at least one byte of `buf`, unless it is empty, and returns how many. They are sent
    /// when the buffer is full, or by [`flush`](Self::flush).
    pub async fn write(&mut self, buf: &[u8]) -> Result<usize, TlsError> {
        // The library would open a record with nothing in it.
        if buf.is_empty() {
            return Ok(0);
        }
        self.check_open()?;
        let result = self.library.write(buf).await;
        self.finish(result)
    }

    /// Sends all that was written, and flushes the socket.
    pub async fn flush(&mut self) -> Result<(), TlsError> {
        self.check_open()?;
        let result = self.library.flush().await;
        self.finish(result)
    }

    /// Sends all that was written, then the notice that nothing follows.
    pub async fn close(self) -> Result<(), TlsError> {
        self.check_open()?;
        match self.library.close().await {
            Ok(_) => Ok(()),
            Err((_, error)) => Err(translate(error)),
        }
    }

    fn check_open(&self) -> Result<(), TlsError> {
        match self.state {
            State::Open => Ok(()),
            State::New | State::Over => Err(TlsError::NotOpen),
        }
    }

    fn finish<T>(&mut self, result: Result<T, embedded_tls::TlsError>) -> Result<T, TlsError> {
        result.map_err(|error| {
            self.state = State::Over;
            translate(error)
        })
    }
}

impl<'a, Socket: Read + Write + 'a> ErrorType for TlsConnection<'a, Socket> {
    type Error = TlsError;
}

impl<'a, Socket: Read + Write + 'a> Read for TlsConnection<'a, Socket> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, TlsError> {
        TlsConnection::read(self, buf).await
    }
}

impl<'a, Socket: Read + Write + 'a> Write for TlsConnection<'a, Socket> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, TlsError> {
        TlsConnection::write(self, buf).await
    }

    async fn flush(&mut self) -> Result<(), TlsError> {
        TlsConnection::flush(self).await
    }
}

/// Lets the other tasks run before each read of the handshake. A socket that already holds the whole
/// answer never waits, and the library, which reads record by record, would compute the certificates,
/// the proof and the end of the handshake in one go.
///
/// Not once the connection is open: a caller that gives up its read for something else that is ready
/// would never get the data that waits in the socket. One poll of a read then computes at most what the
/// socket holds, 2,048 B in the firmware (93 records of 22 B with nothing in them), and ends with the
/// first data: one record, as large as the reception buffer at most.
struct Sharing<Socket> {
    socket: Socket,
    handshake: Handshake,
}

/// Followed from the direction of the bytes: the library does not lend its socket.
#[derive(PartialEq, Eq)]
enum Handshake {
    /// The first message goes out.
    Hello,
    /// The server answers, and its answer is checked.
    Answer,
    /// The client has written again: it accepted the answer, or gave up.
    Over,
}

impl<Socket> Sharing<Socket> {
    fn new(socket: Socket) -> Self {
        Self {
            socket,
            handshake: Handshake::Hello,
        }
    }
}

impl<Socket: ErrorType> ErrorType for Sharing<Socket> {
    type Error = Socket::Error;
}

impl<Socket: Read> Read for Sharing<Socket> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Socket::Error> {
        if self.handshake != Handshake::Over {
            self.handshake = Handshake::Answer;
            yield_now().await;
        }
        self.socket.read(buf).await
    }
}

impl<Socket: Write> Write for Sharing<Socket> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Socket::Error> {
        if self.handshake == Handshake::Answer {
            self.handshake = Handshake::Over;
        }
        self.socket.write(buf).await
    }

    async fn flush(&mut self) -> Result<(), Socket::Error> {
        self.socket.flush().await
    }
}

fn translate(error: embedded_tls::TlsError) -> TlsError {
    use embedded_tls::TlsError as Library;
    match error {
        Library::ConnectionClosed => TlsError::ConnectionClosed,
        Library::IoError => TlsError::ConnectionCut,
        Library::Io(kind) => TlsError::Io(kind),
        Library::InsufficientSpace | Library::EncodeError => TlsError::InsufficientSpace,
        Library::HandshakeAborted(_, alert) => TlsError::Alert(alert as u8),
        Library::CryptoError => TlsError::BadRecordMac,
        Library::InvalidSignature => TlsError::InvalidSignature,
        _ => TlsError::Protocol,
    }
}

/// The random bytes of one connection: 32 for the secret key of the exchange, then 32 that are sent.
fn draw(fill_random: fn(&mut [u8; 64]) -> bool) -> Option<[u8; 64]> {
    let mut bytes = [0; 64];
    if !fill_random(&mut bytes) {
        return None;
    }
    // Zero or too large, all but impossible unless the generator gave nothing: the library would ask
    // for another one, and there is none.
    SecretKey::from_slice(bytes.first_chunk::<32>()?).ok()?;
    Some(bytes)
}
