//! The encrypted connections that Nova opens (change `m6-tls-client`, design D4, D5, D7): the memory
//! of one, its handshake in a box of its own, and what goes before the computations: a store of the
//! user, and the badge reader's transfer.
//!
//! The owner holds the [`Memory`], then the socket, then the [`Connection`], and ends them in the
//! reverse order, which the borrows enforce: the socket goes to [`reset`]. A drop at any wait frees
//! all of it, only the RST is then missing.

use core::cell::Cell;
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, Ordering};

use alloc::boxed::Box;
use alloc::vec::Vec;
use embassy_futures::yield_now;
use embassy_net::tcp::{self, TcpSocket};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embedded_io_async::{ErrorType, Read, Write};
use log::warn;
use tls_client::{CertificateError, TlsConnection, TlsError, Trust, Verifier};

use crate::http::{try_box_with, try_buffer};
use crate::reader_bus;
use crate::restart::user_write_waits;
use crate::rng::{self, Purpose};
use crate::sntp::unix_s;

/// One block: the largest record, or handshake message, that can be received (A6).
const RECEPTION: usize = 6144;
const TCP_RX: usize = 2048;
const TCP_TX: usize = 1024;
/// One record to send.
const EMISSION: usize = 1024;

/// What [`Memory::take`] takes. The handshake takes [`handshake_bytes`] more.
pub const MEMORY_BYTES: usize = RECEPTION + TCP_RX + TCP_TX + EMISSION;

/// The whole handshake, waits for the server included.
pub const HANDSHAKE_MAX: Duration = Duration::from_secs(15);
/// Set by the caller around each read.
pub const READ_MAX: Duration = Duration::from_secs(10);
/// The same, around a write and its flush.
pub const WRITE_MAX: Duration = Duration::from_secs(5);
/// How long one handshake waits for stores in all: one that fails and is tried again must not hold
/// the connection. The longest store takes about 900 ms.
const STORE_WAIT_MAX: Duration = Duration::from_secs(2);
const STORE_POLL: Duration = Duration::from_millis(10);
/// The RST of an aborted socket goes out at the stack's next poll.
const FLUSH_MAX: Duration = Duration::from_millis(200);

/// A [`Memory`] exists.
static TAKEN: AtomicBool = AtomicBool::new(false);

struct One;

impl Drop for One {
    fn drop(&mut self) {
        TAKEN.store(false, Ordering::Release);
    }
}

/// The buffers of one connection; at most one exists. Kept across reconnections.
pub struct Memory {
    reception: Vec<u8>,
    tcp_rx: Vec<u8>,
    tcp_tx: Vec<u8>,
    emission: Vec<u8>,
    bus: Bus,
    _one: One,
}

/// For `TcpSocket::new`.
pub struct Tcp<'a> {
    pub rx: &'a mut [u8],
    pub tx: &'a mut [u8],
}

/// For [`connection`].
pub struct Records<'a> {
    reception: &'a mut [u8],
    emission: &'a mut [u8],
    bus: &'a Bus,
}

impl Memory {
    /// Without a wait, the largest block first, each one down to the HTTP floor. What was taken
    /// before a refusal is freed.
    pub fn take() -> Result<Memory, Error> {
        if TAKEN.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        let one = One;
        let buffer = |n| try_buffer(n).ok_or(Error::NoMemory);
        Ok(Memory {
            reception: buffer(RECEPTION)?,
            tcp_rx: buffer(TCP_RX)?,
            tcp_tx: buffer(TCP_TX)?,
            emission: buffer(EMISSION)?,
            bus: Bus::default(),
            _one: one,
        })
    }

    pub fn split(&mut self) -> (Tcp<'_>, Records<'_>) {
        let tcp = Tcp {
            rx: &mut self.tcp_rx,
            tx: &mut self.tcp_tx,
        };
        let records = Records {
            reception: &mut self.reception,
            emission: &mut self.emission,
            bus: &self.bus,
        };
        (tcp, records)
    }

    /// Zeroes the block where what Nova sends is put before it is encrypted, a password for one. The
    /// socket only had it encrypted.
    pub fn wipe(&mut self) {
        wipe(&mut self.emission);
    }
}

/// Zeroes a buffer about to be freed; `black_box` keeps the compiler from dropping the stores.
pub fn wipe(buf: &mut [u8]) {
    buf.fill(0);
    core::hint::black_box(buf);
}

/// The bus of the badge reader (A27). In a handshake the computations follow the bytes received,
/// and none may fall in a transfer: the bus is held from those bytes to the next wait on the network,
/// never during one, the ACK of our own messages included.
///
/// Before it is taken, a store of the user goes first (D1b): a computation leaves it one turn every
/// few hundred milliseconds, and it needs many.
#[derive(Default)]
struct Bus {
    /// What is left of [`STORE_WAIT_MAX`], zero outside a handshake.
    store_wait: Cell<Duration>,
    /// A handshake is under way, and no wait for the bus has run out in it.
    wanted: Cell<bool>,
    held: Cell<Option<reader_bus::Held>>,
}

impl Bus {
    /// Waits until nothing of the user is left to store. Never while the bus is held.
    async fn let_store_end(&self) {
        while self.store_wait.get() > Duration::MIN && user_write_waits() {
            let started = Instant::now();
            Timer::after(STORE_POLL).await;
            let left = self.store_wait.get().checked_sub(started.elapsed());
            self.store_wait.set(left.unwrap_or_default());
        }
    }

    /// Waits for the end of a transfer, 250 ms at most: then the computation goes on, and so do the
    /// following ones, or a reader that keeps its bus would add 250 ms for each.
    async fn take(&self) {
        if self.wanted.get() {
            let held = reader_bus::quiet().await;
            self.wanted.set(held.is_some());
            self.held.set(held);
        }
    }

    /// Lets a reader that waits for the bus have it. Two pauses: the executor starts with the task
    /// woken last, so after one the handshake would take the bus back before the reader has run.
    async fn free(&self) {
        if self.held.take().is_some() {
            yield_now().await;
            yield_now().await;
        }
    }
}

/// The handshake waits for stores and takes the bus while this lives, a dropped handshake included.
struct Handshaking<'a>(&'a Bus);

impl<'a> Handshaking<'a> {
    fn start(bus: &'a Bus) -> Self {
        bus.wanted.set(true);
        bus.store_wait.set(STORE_WAIT_MAX);
        Self(bus)
    }
}

impl Drop for Handshaking<'_> {
    fn drop(&mut self) {
        self.0.store_wait.set(Duration::MIN);
        self.0.wanted.set(false);
        drop(self.0.held.take());
    }
}

/// The socket as TLS sees it: when bytes arrive, a store of the user ends, then the reader's bus is
/// taken. It is freed before each wait.
pub struct Paced<'a, 's> {
    socket: &'a mut TcpSocket<'s>,
    bus: &'a Bus,
}

impl ErrorType for Paced<'_, '_> {
    type Error = tcp::Error;
}

impl Read for Paced<'_, '_> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, tcp::Error> {
        self.bus.free().await;
        let read = self.socket.read(buf).await?;
        if read > 0 {
            // Bytes already taken: dropped at one of these two waits, this read would lose them. They
            // wait during the handshake only, which ends the connection when it is dropped.
            self.bus.let_store_end().await;
            self.bus.take().await;
        }
        Ok(read)
    }
}

impl Write for Paced<'_, '_> {
    // A write waits while the send buffer is full, a flush until the server has acknowledged all of
    // it: with a link that died, until the handshake is out of time.
    async fn write(&mut self, buf: &[u8]) -> Result<usize, tcp::Error> {
        self.bus.free().await;
        self.socket.write(buf).await
    }

    async fn flush(&mut self) -> Result<(), tcp::Error> {
        self.bus.free().await;
        self.socket.flush().await
    }
}

/// Why a connection did not open.
#[derive(Clone, Copy)]
pub enum Error {
    Busy,
    NoMemory,
    ClockNotSet,
    Timeout,
    Certificate(CertificateError),
    Handshake(TlsError),
}

impl From<TlsError> for Error {
    fn from(error: TlsError) -> Self {
        match error {
            TlsError::Certificate(why) => Self::Certificate(why),
            // A host that no certificate can name.
            TlsError::InvalidHost => Self::Certificate(CertificateError::WrongName),
            TlsError::ClockNotSet => Self::ClockNotSet,
            other => Self::Handshake(other),
        }
    }
}

impl Error {
    pub fn name(self) -> &'static str {
        static NAMES: [&str; 6] = [
            "busy",
            "no_memory",
            "clock_not_set",
            "timeout",
            "tls_certificate",
            "tls_handshake",
        ];
        NAMES[match self {
            Self::Busy => 0,
            Self::NoMemory => 1,
            Self::ClockNotSet => 2,
            Self::Timeout => 3,
            Self::Certificate(_) => 4,
            Self::Handshake(_) => 5,
        }]
    }

    /// Fixed texts. Like [`name`](Self::name), from tables that stay in flash: the names that `{:?}`
    /// writes, and a `match` that gives texts, become switch tables, which esp-hal links into DRAM.
    pub fn reason(self) -> &'static str {
        static CERTIFICATE: [(CertificateError, &str); 10] = [
            (CertificateError::WrongName, "wrong name"),
            (CertificateError::Expired, "expired"),
            (CertificateError::NotYetValid, "not yet valid"),
            (
                CertificateError::NotTheStoredCertificate,
                "not the stored certificate",
            ),
            (CertificateError::UnknownAuthority, "unknown authority"),
            (CertificateError::WrongSignature, "wrong signature"),
            (
                CertificateError::Unsupported,
                "unsupported signature or key",
            ),
            (CertificateError::WrongUsage, "not a server certificate"),
            (CertificateError::TooManySignatures, "too many signatures"),
            (CertificateError::Invalid, "invalid certificate"),
        ];
        static HANDSHAKE: [(TlsError, &str); 6] = [
            (TlsError::BadRecordMac, "record not decrypted"),
            (TlsError::InvalidSignature, "no proof of the key"),
            (TlsError::InsufficientSpace, "record too large"),
            (TlsError::ConnectionClosed, "closed by the server"),
            (TlsError::ConnectionCut, "connection cut"),
            (TlsError::Random, "no random numbers"),
        ];
        match self {
            Self::Busy => "a connection already exists",
            Self::NoMemory => "no memory",
            Self::ClockNotSet => "the clock is not set",
            Self::Timeout => "no handshake in time",
            Self::Certificate(why) => text_of(&CERTIFICATE, why, "certificate refused"),
            Self::Handshake(TlsError::Alert(_)) => "alert from the server",
            Self::Handshake(TlsError::Io(_)) => "transport error",
            Self::Handshake(why) => text_of(&HANDSHAKE, why, "refused message"),
        }
    }
}

fn text_of<T: PartialEq>(texts: &[(T, &'static str)], of: T, other: &'static str) -> &'static str {
    texts
        .iter()
        .find(|(one, _)| *one == of)
        .map_or(other, |(_, text)| text)
}

/// What the caller reads and writes. A dropped call loses nothing (`tls_client::TlsConnection`).
pub type Stream<'a, 's> = TlsConnection<'a, Paced<'a, 's>>;

/// One connection, over a socket that its owner has resolved and connected.
pub struct Connection<'a, 's> {
    /// To be used once [`handshake`](Self::handshake) has succeeded.
    pub tls: Stream<'a, 's>,
    bus: &'a Bus,
}

pub fn connection<'a, 's>(
    socket: &'a mut TcpSocket<'s>,
    records: Records<'a>,
) -> Connection<'a, 's> {
    let bus = records.bus;
    Connection {
        tls: TlsConnection::new(Paced { socket, bus }, records.reception, records.emission),
        bus,
    }
}

impl Connection<'_, '_> {
    /// The boxed handshake, [`HANDSHAKE_MAX`] in all. The box, the verifier and the reader's bus
    /// are free after it, also when this future is dropped. A failure is logged here.
    pub async fn handshake(&mut self, host: &str, trust: Trust<'_>) -> Result<(), Error> {
        let result = self.open(host, trust).await;
        if let Err(error) = result {
            warn!(
                "tls: {host}: handshake: {} ({})",
                error.name(),
                error.reason()
            );
        }
        result
    }

    async fn open(&mut self, host: &str, trust: Trust<'_>) -> Result<(), Error> {
        let handshake = boxed(&mut self.tls, host, trust).ok_or(Error::NoMemory)?;
        let bus = self.bus;
        let _handshaking = Handshaking::start(bus);
        let opening = async {
            // Before the first message: the key of the exchange is computed for it.
            bus.take().await;
            handshake.await
        };
        match with_timeout(HANDSHAKE_MAX, opening).await {
            Ok(opened) => opened.map_err(Error::from),
            Err(_) => Err(Error::Timeout),
        }
    }
}

type Handshake<'f> = Pin<Box<dyn Future<Output = Result<(), TlsError>> + 'f>>;

/// The handshake's future in a heap block of its own, the verifier in it. Never inlined, or the
/// compiler could see through the `dyn` and give the caller the handshake's frame (A11).
#[inline(never)]
fn boxed<'f, 'a: 'f, 's: 'a>(
    tls: &'f mut Stream<'a, 's>,
    host: &'f str,
    trust: Trust<'f>,
) -> Option<Handshake<'f>> {
    let future = try_box_with((tls, host, trust), |(tls, host, trust)| {
        opening(tls, host, trust)
    })
    .ok()?;
    #[cfg(feature = "test-hooks")]
    crate::hooks::note_handshake(size_of_val(&*future));
    Some(Box::into_pin(future))
}

/// Not an `async fn`, whose future would hold its arguments twice.
#[expect(clippy::manual_async_fn)]
fn opening<'f, 'a: 'f, 's: 'a>(
    tls: &'f mut Stream<'a, 's>,
    host: &'f str,
    trust: Trust<'f>,
) -> impl Future<Output = Result<(), TlsError>> + 'f {
    async move {
        let mut verifier = Verifier::new(host, trust)?;
        let opened = tls.open(&mut verifier, unix_s(), random).await;
        #[cfg(feature = "test-hooks")]
        crate::hooks::note_signatures(verifier.signatures());
        opened
    }
}

/// The box of a handshake, held from its start to its end.
pub fn handshake_bytes() -> usize {
    fn bytes_of<A, B, C, R>(_: impl FnOnce(A, B, C) -> R) -> usize {
        size_of::<R>()
    }
    bytes_of(opening)
}

fn random(bytes: &mut [u8; 64]) -> bool {
    rng::fill(Purpose::Tls, bytes).is_ok()
}

/// Abort, [`FLUSH_MAX`] at most for the RST to leave, drop.
pub async fn reset(mut socket: TcpSocket<'_>) {
    socket.abort();
    let _ = with_timeout(FLUSH_MAX, socket.flush()).await;
}
