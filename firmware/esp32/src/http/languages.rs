//! The language routes (change `m6-language-packs`, design D3, D4, D7), each request in a heap future
//! of its own, as the update's. `api::languages` decides who is refused and when a download ends;
//! `pack_path.rs` has the list and the flash calls; the connection to the site is that of an update
//! (`download.rs`), in one try.
//!
//! What an addition holds, in the order taken: the job, MQTT's token, the memory of the connection and
//! the sector, the socket. Every end gives them back in the reverse order, before the answer is written:
//! a client that reads slowly holds nothing. A client that leaves changes nothing.
//!
//! Before each wait of the network, every 250 ms during one and before each flash call, [`goes_on`]
//! looks at what ends a download. A flash call is never in such a wait: it is waited for to its end.
//! Once the addition is committed (`nvs_map::Addition`), its last calls are all made.
//!
//! A reading gives one buffer to the flash and sends it, in turn. A read that is refused, because the
//! pack was replaced or removed, cuts the connection: the body is never ended short.

use alloc::vec::Vec;
use embassy_net::tcp::TcpSocket;
use embassy_time::Duration;
use log::info;
use nvs_map::{FLASH_SECTOR, PACK_READ, PackNext, PackOp, PackRef};
use picoserve::ResponseSent;
use picoserve::io::{Read, Write};
use picoserve::request::RequestParts;
use picoserve::response::{
    Content, ForEachHeader, HeadersIter, IntoResponse, Response, ResponseWriter, StatusCode,
};

use api::error::ApiError;
use api::firmware_update::site::{DownloadFailure, PackRange};
use api::guard::check_host_origin;
use api::languages::{self, Asked, Download, Memory, Unit, packs_read};
use api::queue::LanguageJob;
use api::render::{self, ERROR_BUF, EmptyDoc};
use api::route::Request;
use api::ui::{CACHE_CONTROL, if_none_match_matches};
use evse_core::language::PackCode;

use super::download::{Address, Watch, find, join, receive, restarts, secure, within};
use super::upload::{self, latest, mqtt_left, now_ms, view};
use super::{Api, Args, NULL_ORIGIN, Wanted, read_body, try_buffer};
use crate::config_task::read_config;
use crate::http_socket::Conn;
use crate::pack_path::{Place, build};
use crate::reset_path::Held;
use crate::shared::SLOTS;
use crate::tls::{self, Records};
use crate::{mqtt, ota, sntp, wifi};

/// What an addition takes from the heap once MQTT has left: the connection, the sector, and the box of
/// the handshake (1,712 B).
fn need_bytes() -> usize {
    tls::MEMORY_BYTES + FLASH_SECTOR + tls::handshake_bytes()
}

/// The request, answered.
pub(super) async fn serve<R: Read, W: ResponseWriter<Error = R::Error>>(
    (api, parts, mut body, response_writer): Args<'_, R, W>,
) -> Result<ResponseSent, W::Error> {
    let mut buf = [0u8; ERROR_BUF];
    let wanted = Wanted::of(parts.headers());
    // Not read to its end, it is refused as malformed: the guard of the Host still comes first.
    let read = if wanted.framing_is_bad() {
        None
    } else {
        read_body(&mut body).await.ok()
    };
    let known = parts.headers().get("If-None-Match");
    let done = match asked(api, &parts, &wanted, read) {
        Ok(Asked::Read(code)) => open(api, code, known.map(|known| known.as_raw())),
        Ok(Asked::Add(code)) => add(api, code).await,
        Ok(Asked::Remove(code)) => remove(api.shared.packs, code).await,
        Err(error) => Err(error),
    };
    let (status, headers) = match done {
        Ok(Done::Texts(texts, headers)) => {
            let connection = body.finalize().await?;
            return Response::ok(texts)
                .with_headers(headers)
                .write_to(connection, response_writer)
                .await;
        }
        Ok(Done::Empty(status, headers)) => (status, headers),
        stored_or_refused => {
            let result = stored_or_refused
                .and_then(|_| render::json(200, &EmptyDoc {}, &mut buf).map_err(|_| ApiError::Busy))
                .map(|reply| (reply, Held::none()));
            return upload::answer(api, body, response_writer, "language", result, &mut buf).await;
        }
    };
    let connection = body.finalize().await?;
    Response::empty(status)
        .with_headers(headers)
        .write_to(connection, response_writer)
        .await
}

/// What was done, and what is left to send.
enum Done {
    Stored,
    /// A 304 or a 204.
    Empty(StatusCode, PackHeaders),
    Texts(Texts, PackHeaders),
}

/// `read`: the body, unless it cannot be trusted.
fn asked(
    api: Api,
    parts: &RequestParts<'_>,
    wanted: &Wanted<'_>,
    read: Option<&[u8]>,
) -> Result<Asked, ApiError> {
    let host = wanted.host.get(None);
    let origin = wanted.origin.get(Some(NULL_ORIGIN));
    api.with_policy(|policy| {
        let Some(body) = read else {
            check_host_origin(policy, host, origin)?;
            return Err(ApiError::InvalidBody);
        };
        let request = Request {
            method: parts.method().as_bytes(),
            path: parts.path().encoded().as_bytes(),
            host,
            origin,
            content_type: None,
            authorization: None,
            query: &[],
            websocket_upgrade: false,
            body,
        };
        languages::parse(policy, &request)
    })
}

/// The pack of `code`, to be sent: its length and its `ETag` are those of the very pack that is then read.
#[inline(never)]
fn open(api: Api, code: PackCode, known: Option<&[u8]>) -> Result<Done, ApiError> {
    let packs = api.shared.packs;
    let list = packs.list();
    let (pack, described) = packs_read(packs.each(&list, |at, pack| (at, pack)))?
        .into_iter()
        .find(|(_, pack)| pack.code == code)
        .ok_or(ApiError::NotFound)?;
    let etag = languages::etag(described.crc, described.len);
    let same = known.is_some_and(|known| if_none_match_matches(known, &etag));
    let headers = PackHeaders { etag, pack: !same };
    if same {
        return Ok(Done::Empty(StatusCode::NOT_MODIFIED, headers));
    }
    let texts = Texts {
        packs,
        conn: api.conn,
        pack,
        len: described.len as usize,
        block: try_buffer(PACK_READ).ok_or(ApiError::Busy)?,
    };
    Ok(Done::Texts(texts, headers))
}

/// The headers of a pack, of a 304 about it, or of a 204: no `etag`.
#[derive(Default)]
struct PackHeaders {
    etag: heapless::String<20>,
    pack: bool,
}

impl HeadersIter for PackHeaders {
    fn for_each_header<F: ForEachHeader>(&self, mut f: F) -> Result<F::Output, F::Error> {
        if self.pack {
            f.call("Content-Encoding", languages::CONTENT_ENCODING)?;
            f.call("X-Content-Type-Options", "nosniff")?;
        }
        f.call("Cache-Control", CACHE_CONTROL)?;
        if !self.etag.is_empty() {
            f.call("ETag", self.etag.as_str())?;
        }
        f.finalize()
    }
}

/// The body of a pack, read piece by piece.
struct Texts {
    packs: &'static Place,
    conn: &'static Conn,
    pack: PackRef,
    len: usize,
    block: Vec<u8>,
}

impl Content for Texts {
    fn content_type(&self) -> &'static str {
        languages::CONTENT_TYPE
    }

    fn content_length(&self) -> usize {
        self.len
    }

    async fn write_content<W: Write>(mut self, mut writer: W) -> Result<(), W::Error> {
        let mut at = 0;
        while at < self.len {
            let len = (self.len - at).min(PACK_READ);
            let read = PackOp::Read {
                pack: self.pack,
                at: at as u32,
                block: self.block,
                len,
            };
            let (PackOp::Read { block, .. }, true) = self.packs.call(read).await else {
                // The pack is gone: the connection is reset, with less than was announced.
                info!("language: no longer kept, a reading is cut at {at} B");
                self.conn.close_after_response();
                return Ok(());
            };
            writer
                .write_all(block.get(..len).unwrap_or_default())
                .await?;
            self.block = block;
            at += len;
        }
        Ok(())
    }
}

/// The drops of a removal, to their end or to the first that fails.
async fn remove(packs: &'static Place, code: PackCode) -> Result<Done, ApiError> {
    let kept = packs.kept(|_, pack| pack.code);
    let _job = languages::admit_remove(&SLOTS, kept.as_deref(), packs.storage)?;
    for place in packs.removal(code) {
        let (_, dropped) = packs.call(PackOp::Drop { place }).await;
        if !dropped {
            return Err(ApiError::StorageError);
        }
    }
    info!("language: {} removed", code.code());
    Ok(Done::Empty(StatusCode::NO_CONTENT, PackHeaders::default()))
}

/// The whole addition (design D4, "Order").
async fn add(api: Api, code: PackCode) -> Result<Done, ApiError> {
    let job = admit(api.shared.packs, code)?;
    let waits = || {
        if gives_way() {
            Err(ApiError::Busy)
        } else {
            Ok(u64::MAX)
        }
    };
    let site = find(&waits, api.shared.sta).await?;
    fetch(api, code, &job, site).await?;
    Ok(Done::Stored)
}

/// In one step: nothing here waits. The snapshot is copied here, not in the future of the request.
#[inline(never)]
fn admit(packs: &'static Place, code: PackCode) -> Result<LanguageJob<'static>, ApiError> {
    let kept = packs.kept(|_, pack| pack.code);
    let snapshot = latest();
    let unit = Unit {
        kept: kept.as_deref(),
        capacity: packs.capacity(),
        clock_set: sntp::unix_s().is_some(),
        confirmed: ota::published().is_some_and(|image| image.state().confirmed),
        mqtt_enabled: mqtt_enabled(),
        charger: view(&snapshot),
        slots: &SLOTS,
        access_point: wifi::ap_running(),
        memory: memory(),
    };
    let mut additions = packs.additions.get();
    let job = languages::admit_add(code, &unit, &mut additions, now_ms());
    packs.additions.set(additions);
    job
}

fn memory() -> Memory {
    let free = crate::heap::free().saturating_add(mqtt::held_bytes());
    Memory {
        free_with_mqtt_bytes: bytes(free),
        need_bytes: bytes(need_bytes()),
        reserve_bytes: bytes(ota::HEAP_RESERVE_BYTES),
    }
}

fn bytes(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn mqtt_enabled() -> bool {
    // Not readable: as enabled, the careful side.
    read_config(|c| c.mqtt().enabled).unwrap_or(true)
}

/// A restart, a factory reset, or the access point, which needs the memory of a download (D13).
fn gives_way() -> bool {
    restarts() || wifi::ap_running()
}

/// The milliseconds left of `download`, or what ends it. Never inlined: a snapshot is copied here.
#[inline(never)]
fn goes_on(download: &Download) -> Result<u64, ApiError> {
    if gives_way() {
        return Err(ApiError::Busy);
    }
    let snapshot = latest();
    let charger = view(&snapshot);
    download.check(now_ms(), &SLOTS, mqtt_enabled(), charger.as_ref())
}

/// [`LanguageJob::start`], with the last look at the access point.
#[inline(never)]
fn start(job: &LanguageJob<'_>) -> Result<(mqtt::ResumeToken, Download), ApiError> {
    if gives_way() {
        return Err(ApiError::Busy);
    }
    let snapshot = latest();
    let charger = view(&snapshot);
    job.start(
        now_ms(),
        mqtt_enabled(),
        charger.as_ref(),
        mqtt::request_yield,
    )
}

/// MQTT leaves, then the connection and the pack. What is taken here is given back before it returns:
/// the socket, the memory, then MQTT's token.
async fn fetch(
    api: Api,
    code: PackCode,
    job: &LanguageJob<'_>,
    site: Address,
) -> Result<(), ApiError> {
    let (_resume, download) = start(job)?;
    let watch = || goes_on(&download);
    if !within(&watch, Duration::from_secs(5), mqtt_left()).await? {
        return Err(DownloadFailure::Memory.into());
    }
    // No `.await` from here to the last allocation, but for the box of the handshake.
    memory().after_cut(bytes(crate::heap::free()))?;
    let mut taken = tls::Memory::take().map_err(|_| DownloadFailure::Memory)?;
    let mut sector = try_buffer(FLASH_SECTOR).ok_or(DownloadFailure::Memory)?;
    let (tcp, records) = taken.split();
    let mut socket = TcpSocket::new(api.shared.sta, tcp.rx, tcp.tx);
    let packs = api.shared.packs;
    let ended = store(packs, code, &watch, site, &mut socket, records, &mut sector).await;
    tls::reset(socket).await;
    ended
}

/// The pack from the site to its place, `sector` after `sector`.
async fn store(
    packs: &'static Place,
    code: PackCode,
    watch: Watch<'_>,
    site: Address,
    socket: &mut TcpSocket<'_>,
    records: Records<'_>,
    sector: &mut Vec<u8>,
) -> Result<(), ApiError> {
    let (address, authorities) = site;
    join(watch, address, socket).await?;
    let mut connection = tls::connection(socket, records);
    secure(watch, &mut connection, authorities).await?;
    let tls = &mut connection.tls;
    let (total, etag) = range(watch, tls, code, PackRange::FIRST, sector).await?;
    languages::accept_pack(total, sector)?;
    let mut received = sector.len() as u32;
    // Nothing else adds one meanwhile: the admission found room for it.
    let mut addition = packs.addition(code, total).ok_or(ApiError::LanguagesFull)?;
    loop {
        match addition.next(sector).map_err(|_| ApiError::StorageError)? {
            PackNext::Call(op) => {
                if !addition.committed() {
                    watch()?;
                }
                let (op, ok) = packs.call(op).await;
                addition
                    .back(op, ok, sector)
                    .map_err(|_| ApiError::StorageError)?;
            }
            PackNext::Fill(_) => {
                let next = PackRange::after(received, total, etag);
                range(watch, tls, code, next, sector).await?;
                received = received.saturating_add(sector.len() as u32);
            }
            PackNext::Stored => {
                info!("language: {} stored, {total} B", code.code());
                return Ok(());
            }
        }
    }
}

/// One range of the pack, alone in `sector`: the size of the pack and its `ETag`.
async fn range(
    watch: Watch<'_>,
    tls: &mut tls_client::TlsConnection<'_, tls::Paced<'_, '_>>,
    code: PackCode,
    asked: PackRange,
    sector: &mut Vec<u8>,
) -> Result<(u32, u32), ApiError> {
    // It has the room since it was taken: nothing is allocated.
    sector.resize(FLASH_SECTOR, 0);
    let request = asked.request(build(), code);
    let mut tag = 0;
    let answer = receive(watch, tls, &request, sector, &mut |sector, received| {
        Ok(asked.answer(sector, received)?.map(|(answer, etag)| {
            tag = etag;
            answer
        }))
    })
    .await?;
    sector.truncate(answer.len);
    Ok((answer.total, tag))
}
