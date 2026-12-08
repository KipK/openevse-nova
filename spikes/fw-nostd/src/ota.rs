//! OTA from an HTTP URL into the inactive ota slot, plus the mark-valid / rollback hooks.
//!
//! Flow: `GET /ota/start` -> download `NOVA_OTA_URL` (http only) -> write the next slot ->
//! `activate_next_partition` + state `New` -> reset. After boot the image must be confirmed
//! (`/ota/confirm`, or automatically after 30 s unless built with `NOVA_OTA_AUTOCONFIRM=0`).
//! `/ota/rollback` marks the running image Invalid and resets: the bootloader then boots the
//! other slot, provided it was built with rollback support (an L3 question on the 4 MB units).
//! `NOVA_OTA_FAIL_BOOT=1` builds a deliberately failing image (panics 10 s after boot, never
//! confirms) for the forced-rollback test.

use core::fmt::Write as _;

use embassy_futures::select::{Either, select};
use embassy_net::{Stack, tcp::TcpSocket};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, mutex::Mutex};
use embassy_time::{Duration, Timer, with_timeout};
use embedded_io_async::Write;
use embedded_storage::nor_flash::NorFlash;
use esp_bootloader_esp_idf::{
    ota::OtaImageState, ota_updater::OtaUpdater, partitions::PARTITION_TABLE_MAX_LEN,
};
use esp_storage::FlashStorage;
use log::info;
use static_cell::StaticCell;

const OTA_URL: Option<&str> = option_env!("NOVA_OTA_URL");
const AUTOCONFIRM: bool = !env_is(option_env!("NOVA_OTA_AUTOCONFIRM"), b"0");
const FAIL_BOOT: bool = env_is(option_env!("NOVA_OTA_FAIL_BOOT"), b"1");

/// `str` comparison is not const-stable yet, so compare bytes.
const fn env_is(value: Option<&str>, expected: &[u8]) -> bool {
    match value {
        Some(v) => {
            let v = v.as_bytes();
            if v.len() != expected.len() {
                return false;
            }
            let mut i = 0;
            while i < v.len() {
                if v[i] != expected[i] {
                    return false;
                }
                i += 1;
            }
            true
        }
        None => false,
    }
}
const SECTOR: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Start,
    Confirm,
    Rollback,
}

static COMMANDS: Channel<CriticalSectionRawMutex, Command, 2> = Channel::new();
static STATUS: Mutex<CriticalSectionRawMutex, heapless::String<64>> =
    Mutex::new(heapless::String::new());

/// Queue a command for the OTA task (never blocks the HTTP handler).
pub fn request(command: Command) -> &'static str {
    match COMMANDS.try_send(command) {
        Ok(()) => "queued\n",
        Err(_) => "busy\n",
    }
}

pub fn status_line() -> heapless::String<64> {
    STATUS
        .try_lock()
        .map(|s| s.clone())
        .unwrap_or_else(|_| heapless::String::new())
}

fn set_status(args: core::fmt::Arguments<'_>) {
    info!("ota: {}", args);
    if let Ok(mut s) = STATUS.try_lock() {
        s.clear();
        let _ = s.write_fmt(args);
    }
}

#[repr(align(4))]
struct Sector([u8; SECTOR]);
static SECTOR_BUF: StaticCell<Sector> = StaticCell::new();
static PT_BUF: StaticCell<[u8; PARTITION_TABLE_MAX_LEN]> = StaticCell::new();

#[derive(Debug)]
enum OtaError {
    Url,
    Resolve,
    Connect,
    Http,
    TooBig,
    BadImage,
    Flash,
    Io,
}

struct Url<'a> {
    host: &'a str,
    port: u16,
    path: &'a str,
}

fn parse_url(url: &str) -> Result<Url<'_>, OtaError> {
    let rest = url.strip_prefix("http://").ok_or(OtaError::Url)?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().map_err(|_| OtaError::Url)?),
        None => (authority, 80),
    };
    Ok(Url { host, port, path })
}

#[embassy_executor::task]
pub async fn ota_task(stack: Stack<'static>, mut flash: FlashStorage<'static>) -> ! {
    let pt_buf = PT_BUF.init([0; PARTITION_TABLE_MAX_LEN]);
    let sector = SECTOR_BUF.init(Sector([0xFF; SECTOR]));

    let mut updater = match OtaUpdater::new(&mut flash, pt_buf) {
        Ok(u) => u,
        Err(e) => {
            set_status(format_args!("no ota layout: {:?}", e));
            loop {
                Timer::after(Duration::from_secs(3600)).await;
            }
        }
    };

    match updater.current_ota_state() {
        Ok(state) => set_status(format_args!("boot state {:?}", state)),
        Err(e) => set_status(format_args!("boot state unreadable: {:?}", e)),
    }
    let unconfirmed = matches!(
        updater.current_ota_state(),
        Ok(OtaImageState::New | OtaImageState::PendingVerify)
    );

    if FAIL_BOOT {
        // Deliberately failing image: crash before ever confirming.
        Timer::after(Duration::from_secs(10)).await;
        panic!("NOVA_OTA_FAIL_BOOT: deliberate failure to test rollback");
    }

    let auto_confirm = async {
        if unconfirmed && AUTOCONFIRM {
            Timer::after(Duration::from_secs(30)).await;
            Command::Confirm
        } else {
            core::future::pending::<Command>().await
        }
    };
    let mut auto_confirm = core::pin::pin!(auto_confirm);

    loop {
        let command = match select(COMMANDS.receive(), auto_confirm.as_mut()).await {
            Either::First(c) | Either::Second(c) => c,
        };
        match command {
            Command::Confirm => match updater.set_current_ota_state(OtaImageState::Valid) {
                Ok(()) => set_status(format_args!("image confirmed valid")),
                Err(e) => set_status(format_args!("confirm failed: {:?}", e)),
            },
            Command::Rollback => {
                match updater.set_current_ota_state(OtaImageState::Invalid) {
                    Ok(()) => set_status(format_args!("marked invalid, resetting")),
                    Err(e) => set_status(format_args!("mark invalid failed: {:?}", e)),
                }
                Timer::after(Duration::from_millis(300)).await;
                esp_hal::system::software_reset();
            }
            Command::Start => {
                let Some(url) = OTA_URL else {
                    set_status(format_args!("NOVA_OTA_URL not set at build time"));
                    continue;
                };
                match download(stack, url, &mut updater, &mut sector.0).await {
                    Ok(bytes) => {
                        set_status(format_args!("wrote {} bytes, switching slot", bytes));
                        let switched = updater
                            .activate_next_partition()
                            .and_then(|()| updater.set_current_ota_state(OtaImageState::New));
                        match switched {
                            Ok(()) => {
                                Timer::after(Duration::from_millis(500)).await;
                                esp_hal::system::software_reset();
                            }
                            Err(e) => set_status(format_args!("slot switch failed: {:?}", e)),
                        }
                    }
                    Err(e) => set_status(format_args!("download failed: {:?}", e)),
                }
            }
        }
    }
}

async fn download(
    stack: Stack<'static>,
    url: &str,
    updater: &mut OtaUpdater<'_, '_>,
    sector: &mut [u8; SECTOR],
) -> Result<usize, OtaError> {
    let url = parse_url(url)?;
    let ip = crate::mqtt::resolve(stack, url.host)
        .await
        .ok_or(OtaError::Resolve)?;

    let mut rx = [0u8; 2048];
    let mut tx = [0u8; 256];
    let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
    socket.set_timeout(Some(Duration::from_secs(15)));
    socket
        .connect((ip, url.port))
        .await
        .map_err(|_| OtaError::Connect)?;

    let mut request = heapless::String::<192>::new();
    write!(
        request,
        "GET {} HTTP/1.0\r\nHost: {}\r\nConnection: close\r\n\r\n",
        url.path, url.host
    )
    .map_err(|_| OtaError::Url)?;
    socket
        .write_all(request.as_bytes())
        .await
        .map_err(|_| OtaError::Io)?;

    // Headers: read until CRLFCRLF, keep any body bytes that came with them.
    let mut head = [0u8; 512];
    let mut filled = 0;
    let body_start = loop {
        let n = socket
            .read(&mut head[filled..])
            .await
            .map_err(|_| OtaError::Io)?;
        if n == 0 {
            return Err(OtaError::Http);
        }
        filled += n;
        if let Some(i) = head[..filled].windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if filled == head.len() {
            return Err(OtaError::Http);
        }
    };
    if !head[..filled].starts_with(b"HTTP/1.") || &head[9..12] != b"200" {
        return Err(OtaError::Http);
    }

    let (mut region, slot) = updater.next_partition().map_err(|_| OtaError::Flash)?;
    let capacity = region.capacity();
    let mut nor = region.as_nor_flash().map_err(|_| OtaError::Flash)?;
    set_status(format_args!(
        "writing slot {:?}, capacity {}",
        slot, capacity
    ));

    let mut total = 0usize;
    let mut in_sector = 0usize;
    let mut pending: &[u8] = &head[body_start..filled];
    let mut first = true;
    loop {
        // Fill the sector buffer from `pending` then from the socket.
        while in_sector < SECTOR {
            if pending.is_empty() {
                let mut buf = [0u8; 512];
                let want = (SECTOR - in_sector).min(buf.len());
                let n = with_timeout(Duration::from_secs(15), socket.read(&mut buf[..want]))
                    .await
                    .map_err(|_| OtaError::Io)?
                    .map_err(|_| OtaError::Io)?;
                if n == 0 {
                    break;
                }
                sector[in_sector..in_sector + n].copy_from_slice(&buf[..n]);
                in_sector += n;
            } else {
                let n = pending.len().min(SECTOR - in_sector);
                sector[in_sector..in_sector + n].copy_from_slice(&pending[..n]);
                pending = &pending[n..];
                in_sector += n;
            }
        }
        if in_sector == 0 {
            break;
        }
        if first {
            // ESP image magic.
            if sector[0] != 0xE9 {
                return Err(OtaError::BadImage);
            }
            first = false;
        }
        if total + SECTOR > capacity {
            return Err(OtaError::TooBig);
        }
        // Pad the final partial sector with erased flash value; word-aligned length.
        sector[in_sector..].fill(0xFF);
        let offset = total as u32;
        nor.erase(offset, offset + SECTOR as u32)
            .map_err(|_| OtaError::Flash)?;
        nor.write(offset, &sector[..])
            .map_err(|_| OtaError::Flash)?;
        total += in_sector;
        let last = in_sector < SECTOR;
        in_sector = 0;
        if last {
            break;
        }
        // Keep the executor (Wi-Fi, HTTP) alive between 4 KB flash operations.
        Timer::after(Duration::from_millis(1)).await;
    }
    if total == 0 {
        return Err(OtaError::BadImage);
    }
    Ok(total)
}
