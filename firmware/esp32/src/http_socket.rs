//! The TCP socket the HTTP server hands to picoserve (task 5.1, design D12): a `TcpSocket` plus two
//! rules picoserve does not have.
//!
//! * One deadline per response. picoserve's write timeout is per write call, so a reader that opens
//!   its window a few bytes every under-2 s keeps a connection, and the buffers it holds, for as long
//!   as it likes. Here the first write of a response starts a clock of `RESPONSE_WRITE` and every
//!   later write and flush of that response runs against the same deadline; a successful flush (the
//!   end of a response, or later of one WebSocket message) or the start of the next read clears it.
//!   An expired deadline is a reset of the connection, as for any peer that stops reading.
//! * Close after this response. The handler cannot end a keep-alive connection by itself, and
//!   a request whose framing cannot be trusted (design D12) must not have its leftover bytes read as
//!   the next request (picoserve has already buffered them, so refusing further reads is not
//!   enough). After `Conn::close_after_response`, the flush that ends the response reports a reset:
//!   by then every byte of the answer has been sent and acknowledged, and picoserve aborts the
//!   connection instead of reading on.
//!
//! Both are per connection, so each connection task owns one `Conn` (a static of `http`).

use core::cell::Cell;
use core::sync::atomic::{AtomicBool, Ordering};

use embassy_net::tcp::{self, TcpReader, TcpSocket, TcpWriter};
use embassy_time::{Duration, Instant, with_deadline};
use picoserve::io::{BaseWrite, ErrorType, Read, Socket, Write};
use picoserve::mem::BorrowedCursor;
use picoserve::{EmbassyRuntime, Timeouts, Timer};

/// Spec `http-server` "Slow peers are cut off": a response must be written within 2 s.
pub const RESPONSE_WRITE: Duration = Duration::from_secs(2);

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
    deadline: Cell<Option<Instant>>,
}

impl<'s> GuardedSocket<'s> {
    pub fn new(socket: TcpSocket<'s>, conn: &'static Conn) -> Self {
        GuardedSocket {
            socket,
            conn,
            deadline: Cell::new(None),
        }
    }
}

pub struct GuardedReader<'a> {
    inner: TcpReader<'a>,
    deadline: &'a Cell<Option<Instant>>,
}

pub struct GuardedWriter<'a> {
    inner: TcpWriter<'a>,
    conn: &'static Conn,
    deadline: &'a Cell<Option<Instant>>,
}

impl ErrorType for GuardedReader<'_> {
    type Error = tcp::Error;
}

impl Read for GuardedReader<'_> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        // A new request (or more of this one) begins: the last response is over.
        self.deadline.set(None);
        self.inner.read(buf).await
    }
}

impl GuardedWriter<'_> {
    /// The deadline of the response being written, started by its first write.
    fn deadline(&self) -> Instant {
        match self.deadline.get() {
            Some(at) => at,
            None => {
                let at = Instant::now() + RESPONSE_WRITE;
                self.deadline.set(Some(at));
                at
            }
        }
    }
}

impl ErrorType for GuardedWriter<'_> {
    type Error = tcp::Error;
}

/// What a write that missed its deadline looks like to picoserve.
fn run_out<T>(
    late: Result<Result<T, tcp::Error>, embassy_time::TimeoutError>,
) -> Result<T, tcp::Error> {
    late.unwrap_or(Err(tcp::Error::ConnectionReset))
}

impl BaseWrite for GuardedWriter<'_> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        let at = self.deadline();
        run_out(with_deadline(at, self.inner.write(buf)).await)
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        let at = self.deadline();
        let flushed = run_out(with_deadline(at, self.inner.flush()).await);
        if flushed.is_ok() {
            self.deadline.set(None);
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
        let at = self.deadline();
        run_out(with_deadline(at, Write::write_with(&mut self.inner, f)).await)
    }
}

impl<'s> Socket<EmbassyRuntime> for GuardedSocket<'s> {
    type Error = tcp::Error;
    type ReadHalf<'a>
        = GuardedReader<'a>
    where
        's: 'a;
    type WriteHalf<'a>
        = GuardedWriter<'a>
    where
        's: 'a;

    fn split(&mut self) -> (Self::ReadHalf<'_>, Self::WriteHalf<'_>) {
        let (reader, writer) = self.socket.split();
        (
            GuardedReader {
                inner: reader,
                deadline: &self.deadline,
            },
            GuardedWriter {
                inner: writer,
                conn: self.conn,
                deadline: &self.deadline,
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
