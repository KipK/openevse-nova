//! The TCP socket the HTTP server hands to picoserve (task 5.1, design D12): a `TcpSocket` plus two
//! rules picoserve does not have, both on the write half.
//!
//! * One deadline per kilobyte of a response. picoserve's write timeout is per write call, so a
//!   reader that opens its window a few bytes every under-2 s keeps a connection, and the buffers it
//!   holds, for as long as it likes. Here every write and flush runs against the clock of
//!   `api::write_bound`: 2 s from the response's first write, 4 s from each further kilobyte the
//!   socket takes (task 5.10: a whole-response bound cut a UI bundle on a slow link; 4 s outlasts
//!   a segment whose retransmission is lost too, smoltcp's 1 s + 2 s) but never past 30 s after the
//!   first write (safety review of 5.10), cleared only by a successful flush (picoserve
//!   flushes at the end of every response, and a WebSocket path flushes per message). A read never
//!   touches it: a peer that sends a frame every under 2 s must not be able to reset the clock of a
//!   slow-drip reader (task 5.8). An expired deadline is a reset of the connection, as for any peer
//!   that stops reading.
//! * Close after this response. The handler cannot end a keep-alive connection by itself, and
//!   a request whose framing cannot be trusted (design D12) must not have its leftover bytes read as
//!   the next request (picoserve has already buffered them, so refusing further reads is not
//!   enough). After `Conn::close_after_response`, the flush that ends the response reports a reset:
//!   by then every byte of the answer has been sent and acknowledged, and picoserve aborts the
//!   connection instead of reading on.
//!
//! Both are per connection, so each connection task owns one `Conn` (a static of `http`).

use core::sync::atomic::{AtomicBool, Ordering};

use api::write_bound::{CHUNK_BOUND_MS, WriteBound};
use embassy_net::tcp::{self, TcpReader, TcpSocket, TcpWriter};
use embassy_time::{Duration, Instant, with_deadline};
use log::warn;
use picoserve::io::{BaseWrite, ErrorType, Socket, Write};
use picoserve::mem::BorrowedCursor;
use picoserve::{EmbassyRuntime, Timeouts, Timer};

/// Spec `http-server` "Slow peers are cut off": picoserve's own per-write timeout, the longest
/// bound of `WriteBound` (4 s), so that on the guarded writer the guard's deadline, which is never
/// later, always decides. `abort` and `shutdown` below hand picoserve the raw `TcpSocket`, so the
/// last flush of a closing connection (the RST, or the FIN after up to 5 s for the peer to close
/// its side) is bounded by this 4 s alone: a peer that never acknowledges the FIN holds the
/// connection task for 5 s + 4 s after its last answer.
pub const RESPONSE_WRITE: Duration = Duration::from_millis(CHUNK_BOUND_MS);

/// Per-connection flag shared between the request handler and the socket.
pub struct Conn {
    close: AtomicBool,
}

impl Conn {
    pub const fn new() -> Conn {
        Conn {
            close: AtomicBool::new(false),
        }
    }

    /// Call after the request body has been read and before the answer is written.
    pub fn close_after_response(&self) {
        self.close.store(true, Ordering::Relaxed);
    }

    /// A new connection starts open.
    pub fn reopen(&self) {
        self.close.store(false, Ordering::Relaxed);
    }

    fn must_close(&self) -> bool {
        self.close.load(Ordering::Relaxed)
    }
}

pub struct GuardedSocket<'s> {
    socket: TcpSocket<'s>,
    conn: &'static Conn,
}

impl<'s> GuardedSocket<'s> {
    pub fn new(socket: TcpSocket<'s>, conn: &'static Conn) -> Self {
        GuardedSocket { socket, conn }
    }
}

pub struct GuardedWriter<'a> {
    inner: TcpWriter<'a>,
    conn: &'static Conn,
    /// The write bound of the response being written.
    bound: WriteBound,
}

impl GuardedWriter<'_> {
    fn deadline(&mut self) -> Instant {
        Instant::from_millis(self.bound.deadline_ms(Instant::now().as_millis()))
    }
}

impl ErrorType for GuardedWriter<'_> {
    type Error = tcp::Error;
}

/// What a write that missed its deadline looks like to picoserve: a reset, logged with the time the
/// deadline was armed (the message's first write or its last full kilobyte), its bound (2 or 4 s)
/// and the time of the first write, which the 30 s cap counts from (the L2 tests read them).
fn run_out<T>(
    bound: &WriteBound,
    late: Result<Result<T, tcp::Error>, embassy_time::TimeoutError>,
) -> Result<T, tcp::Error> {
    late.unwrap_or_else(|_| {
        warn!(
            "http: write deadline missed (armed at {} ms for {} ms, response started at {} ms), connection reset",
            bound.armed_at_ms().unwrap_or_default(),
            bound.bound_ms(),
            bound.started_at_ms().unwrap_or_default()
        );
        Err(tcp::Error::ConnectionReset)
    })
}

impl BaseWrite for GuardedWriter<'_> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        let at = self.deadline();
        let written = run_out(&self.bound, with_deadline(at, self.inner.write(buf)).await)?;
        self.bound.written(written, Instant::now().as_millis());
        Ok(written)
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        let at = self.deadline();
        let flushed = run_out(&self.bound, with_deadline(at, self.inner.flush()).await);
        if flushed.is_ok() {
            self.bound.flushed();
            if self.conn.must_close() {
                return Err(tcp::Error::ConnectionReset);
            }
        }
        flushed
    }
}

impl Write for GuardedWriter<'_> {
    async fn write_with<F: FnOnce(BorrowedCursor<'_>) -> R, R>(
        &mut self,
        f: F,
    ) -> Result<R, Self::Error> {
        // No progress is counted here (the cursor's fill is not seen): headers and formatted text,
        // short; a body goes through `write`.
        let at = self.deadline();
        run_out(
            &self.bound,
            with_deadline(at, Write::write_with(&mut self.inner, f)).await,
        )
    }
}

impl<'s> Socket<EmbassyRuntime> for GuardedSocket<'s> {
    type Error = tcp::Error;
    type ReadHalf<'a>
        = TcpReader<'a>
    where
        's: 'a;
    type WriteHalf<'a>
        = GuardedWriter<'a>
    where
        's: 'a;

    fn split(&mut self) -> (Self::ReadHalf<'_>, Self::WriteHalf<'_>) {
        let (reader, writer) = self.socket.split();
        (
            reader,
            GuardedWriter {
                inner: writer,
                conn: self.conn,
                bound: WriteBound::new(),
            },
        )
    }

    async fn abort<T: Timer<EmbassyRuntime>>(
        self,
        timeouts: &Timeouts,
        timer: &T,
    ) -> Result<(), picoserve::Error<Self::Error>> {
        <TcpSocket<'s> as Socket<EmbassyRuntime>>::abort(self.socket, timeouts, timer).await
    }

    async fn shutdown<T: Timer<EmbassyRuntime>>(
        self,
        timeouts: &Timeouts,
        timer: &T,
    ) -> Result<(), picoserve::Error<Self::Error>> {
        <TcpSocket<'s> as Socket<EmbassyRuntime>>::shutdown(self.socket, timeouts, timer).await
    }
}
