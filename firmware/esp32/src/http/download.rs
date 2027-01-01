//! `POST /api/v1/installer/firmware/download` (change `m6-github-update`, design D3, D4): the charger
//! fetches a published version itself, in ranges of one flash sector over HTTPS, and installs it as an
//! upload would be. The request stays open until the 202 or the refusal. Like an upload, it has a
//! future of its own on the heap.
//!
//! What it shares with the upload is in `upload.rs`: [`ready`] (PIN, hold, MQTT's memory), [`Image`]
//! and the switch. `api::firmware_update` holds the address and the reading of the answers (`site`),
//! and decides what is tried again (`attempts`). Here are the memory, the network and the clocks.
//!
//! The memory of the connection and the work block are taken in the step that follows MQTT's, and kept
//! until the last sector: a connection that is lost is opened again with the same memory. The socket
//! ends before that memory, and both before MQTT may come back, or the unit would have one socket too
//! many.
//!
//! Only whole ranges go to the image: a range that is cut leaves nothing to undo. A client that leaves
//! changes nothing, the update goes on.

use embassy_futures::select::{Either, select};
use embassy_net::dns::DnsQueryType;
use embassy_net::tcp::TcpSocket;
use embassy_net::{IpEndpoint, Stack};
use embassy_time::{Duration, Timer, with_timeout};
use log::info;
use picoserve::ResponseSent;
use picoserve::io::Read;
use picoserve::request::{RequestBodyConnection, RequestParts};
use picoserve::response::ResponseWriter;

use api::error::ApiError;
use api::firmware_update::attempts::{Attempts, Now, Step};
use api::firmware_update::site::{Answer, Chip, DownloadFailure, HOST, PORT, Range, Version};
use api::firmware_update::{ACCEPTED_BUF, ContentLength, admit_download};
use api::render::Reply;
use tls_client::{LETS_ENCRYPT, TlsConnection, TlsError, Trust, TrustAnchor};

use super::upload::{Image, Ready, Written, admission, answer, now_ms, ready, request_of, switch};
use super::{Api, Wanted, read_body};
use crate::reset_path::Held;
use crate::shared::SLOTS;
use crate::tls::{self, Memory, Paced, Records};
use crate::{net, restart, sntp};

/// The longest waits for the name and for the connection. Those of TLS are in `tls.rs`.
const NAME_MAX: Duration = Duration::from_secs(10);
const CONNECT_MAX: Duration = Duration::from_secs(10);
/// How often a wait of the network looks for a restart.
const RESTART_POLL: Duration = Duration::from_millis(250);

#[cfg(feature = "esp32")]
const CHIP: Chip = Chip::Esp32;
#[cfg(feature = "esp32s3")]
const CHIP: Chip = Chip::Esp32s3;

/// The request, answered.
pub(super) async fn serve<R: Read, W: ResponseWriter<Error = R::Error>>(
    api: Api,
    parts: RequestParts<'_>,
    mut body: RequestBodyConnection<'_, R>,
    response_writer: W,
) -> Result<ResponseSent, W::Error> {
    let mut buf = [0u8; ACCEPTED_BUF];
    let result = download(api, &parts, &mut body, &mut buf).await;
    answer(api, body, response_writer, result, &mut buf).await
}

/// Admission, download and switch; the 202 rendered into `buf` with its restart token.
async fn download<R: Read>(
    api: Api,
    parts: &RequestParts<'_>,
    body: &mut RequestBodyConnection<'_, R>,
    buf: &mut [u8],
) -> Result<(Reply, Held), ApiError> {
    let wanted = Wanted::of(parts.headers());
    // Not read to its end, it is refused as malformed: the guard of the Host still comes first.
    let asked = if wanted.framing_is_bad() {
        None
    } else {
        read_body(body).await.ok()
    };
    let length = asked.map_or(ContentLength::Malformed, |body| {
        ContentLength::Bytes(body.len() as u64)
    });
    let request = request_of(parts, &wanted, length);
    let asked = asked.unwrap_or_default();
    let clock_set = sntp::unix_s().is_some();
    let (version, check, admitted) = admission(api, tls::MEMORY_BYTES, |policy, unit, auth| {
        admit_download(policy, &request, asked, clock_set, unit, auth, now_ms())
    })?;
    let ready = ready(api, check, admitted).await?;
    let written = fetch(api.shared.sta, &ready, &version).await?;
    switch(ready, written, buf).await
}

/// The whole image into the slot, over as many connections as [`Attempts`] allows. What it takes is
/// back in the heap when it returns.
async fn fetch(
    stack: Stack<'static>,
    ready: &Ready,
    version: &Version,
) -> Result<Written, ApiError> {
    // No `.await` since the MQTT session was seen holding nothing.
    let mut memory = Memory::take().map_err(refusal)?;
    let mut image = Image::new(ready)?;
    let mut site = Site {
        stack,
        version,
        attempts: Attempts::new(now_ms()),
    };
    while !image.complete() {
        // `Ask` is for an open connection only, and there is none here.
        if let Step::Wait { ms } = site.attempts.next(&now(stack))? {
            Timer::after_millis(ms).await;
            continue;
        }
        let (tcp, records) = memory.split();
        let mut socket = TcpSocket::new(stack, tcp.rx, tcp.tx);
        let ended = site
            .connection(&mut socket, records, ready, &mut image)
            .await;
        tls::reset(socket).await;
        match ended {
            Ok(()) => {}
            Err(End::Update(error)) => return Err(error),
            Err(End::Connection(error)) => {
                info!(
                    "ota: upload {}: the connection to the site ended at {} B ({})",
                    ready.live.number(),
                    image.received,
                    reason(error)
                );
                site.attempts.failed(&now(stack), error)?;
            }
        }
    }
    image.written()
}

/// Why a connection ended before the last byte.
enum End {
    /// It failed. [`Attempts::failed`] says whether another one follows.
    Connection(ApiError),
    /// The image is refused, or [`Attempts::next`] ends the update.
    Update(ApiError),
}

impl From<ApiError> for End {
    fn from(error: ApiError) -> Self {
        Self::Connection(error)
    }
}

impl From<DownloadFailure> for End {
    fn from(failure: DownloadFailure) -> Self {
        Self::Connection(failure.into())
    }
}

/// The version on its site.
struct Site<'a> {
    stack: Stack<'static>,
    version: &'a Version,
    attempts: Attempts,
}

impl Site<'_> {
    /// One connection, from the name to the last byte of the image. Every opening is here, the next
    /// ones as the first: the handshake is on the stack above this function.
    async fn connection(
        &mut self,
        socket: &mut TcpSocket<'_>,
        records: Records<'_>,
        ready: &Ready,
        image: &mut Image,
    ) -> Result<(), End> {
        // Without an answer in time the name is not found either.
        let (address, authorities) = self
            .within(NAME_MAX, address(self.stack))
            .await
            .map_err(|_| DownloadFailure::Dns)??;
        self.within(CONNECT_MAX, socket.connect(address))
            .await?
            .map_err(|_| DownloadFailure::Tcp)?;
        let mut connection = tls::connection(socket, records);
        let trust = Trust {
            authorities,
            certificate: None,
        };
        self.within(tls::HANDSHAKE_MAX, connection.handshake(HOST, trust))
            .await?
            .map_err(refusal)?;
        while !image.complete() {
            // Always `Ask`, with a connection open.
            self.attempts.next(&now(self.stack)).map_err(End::Update)?;
            let range = image.next_range();
            let sector = image.sector().map_err(End::Update)?;
            let answer = self.range(&mut connection.tls, range, sector).await?;
            self.attempts.received();
            self.keep(range, answer, ready, image)
                .await
                .map_err(End::Update)?;
        }
        Ok(())
    }

    /// The range goes to the image. The first one gives its size.
    async fn keep(
        &self,
        range: Range,
        answer: Answer,
        ready: &Ready,
        image: &mut Image,
    ) -> Result<(), ApiError> {
        if range == Range::FIRST {
            image.announce(ready.upload.fits(answer.total.into())?, ready);
        }
        image.got(answer.len, ready, Some(self.version)).await
    }

    /// Asks for one range and receives the whole of it at the front of `sector`.
    async fn range(
        &self,
        tls: &mut TlsConnection<'_, Paced<'_, '_>>,
        range: Range,
        sector: &mut [u8],
    ) -> Result<Answer, ApiError> {
        let request = range.request(self.version, CHIP);
        let send = async {
            let mut left = request.as_slice();
            while !left.is_empty() {
                let sent = tls.write(left).await?;
                left = left.get(sent..).unwrap_or_default();
            }
            tls.flush().await
        };
        self.within(tls::WRITE_MAX, send).await?.map_err(lost)?;
        let mut received = 0;
        let answer = loop {
            received += self.read(tls, sector.get_mut(received..)).await?;
            if let Some(answer) = range.answer(sector, received)? {
                break answer;
            }
        };
        received = answer.received;
        while received < answer.len {
            received += self.read(tls, sector.get_mut(received..answer.len)).await?;
        }
        Ok(answer)
    }

    /// At least one byte, at the front of `room`.
    async fn read(
        &self,
        tls: &mut TlsConnection<'_, Paced<'_, '_>>,
        room: Option<&mut [u8]>,
    ) -> Result<usize, ApiError> {
        let room = room.ok_or(DownloadFailure::Http)?;
        self.within(tls::READ_MAX, tls.read(room))
            .await?
            .map_err(lost)
    }

    /// One wait of the network: `limit` at most, no longer than what is left of the download, and
    /// ended by a restart or a factory reset. What is dropped here ends the connection: each error
    /// leads out of [`Self::connection`].
    async fn within<T>(
        &self,
        limit: Duration,
        wait: impl Future<Output = T>,
    ) -> Result<T, ApiError> {
        let limit = Duration::from_millis(self.attempts.at_most(limit.as_millis(), now_ms()));
        match select(with_timeout(limit, wait), restart_asked()).await {
            Either::First(ended) => ended.map_err(|_| DownloadFailure::Timeout.into()),
            Either::Second(()) => Err(ApiError::Busy),
        }
    }
}

fn restarts() -> bool {
    restart::requested() || SLOTS.is_latched()
}

async fn restart_asked() {
    while !restarts() {
        Timer::after(RESTART_POLL).await;
    }
}

/// Never inlined: the latest state of the charger is copied here, not on the stack of a handshake.
#[inline(never)]
fn now(stack: Stack<'static>) -> Now {
    Now {
        now_ms: now_ms(),
        has_address: net::station_address(stack).is_some(),
        user_write_waits: restart::user_write_waits(),
        restart_asked: restarts(),
    }
}

/// The address of the site, and the authorities that its certificate may come from.
async fn address(
    stack: Stack<'static>,
) -> Result<(IpEndpoint, &'static [TrustAnchor<'static>]), DownloadFailure> {
    #[cfg(feature = "test-hooks")]
    if let Some(site) = crate::hooks::update_site() {
        return Ok(site);
    }
    match stack.dns_query(HOST, DnsQueryType::A).await {
        Ok(found) if let Some(&address) = found.first() => {
            Ok((IpEndpoint::new(address, PORT), &LETS_ENCRYPT))
        }
        _ => Err(DownloadFailure::Dns),
    }
}

fn refusal(error: tls::Error) -> ApiError {
    match error {
        tls::Error::Busy | tls::Error::NoMemory => ApiError::Busy,
        tls::Error::ClockNotSet => ApiError::ClockNotSet,
        tls::Error::Timeout => DownloadFailure::Timeout.into(),
        tls::Error::Certificate(_) => DownloadFailure::TlsCertificate.into(),
        tls::Error::Handshake(_) => DownloadFailure::TlsHandshake.into(),
    }
}

/// An open connection that fails. A record that does not fit is an answer that is not the site's.
fn lost(error: TlsError) -> ApiError {
    match error {
        TlsError::InsufficientSpace => DownloadFailure::Http,
        _ => DownloadFailure::Tcp,
    }
    .into()
}

fn reason(error: ApiError) -> &'static str {
    match error {
        ApiError::DownloadFailed { reason } => reason.reason(),
        other => other.code(),
    }
}
