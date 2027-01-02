//! The `test-hooks` routes (change `m1-firmware-integration`, task 5.2, design D13). The whole module
//! exists only with the `test-hooks` feature, which `build.rs` allows only for `NOVA_IMAGE=test` or
//! `emu`: a release image has neither the code nor the routes (`/debug/...` then falls through to
//! `api::route::dispatch` and is a plain 404, spec "Hook route on a release image").
//!
//! Routes, all behind the API guard (Host, Origin; `http.rs` runs it first) and, on esp32 bench
//! images, a live installer session (`installer_gate`; sessions come from the login route of task
//! 5.6; esp32s3 L2 images and the esp32 `emu` image have no such gate unless built with
//! `force-hook-gate`):
//!
//! | route | effect |
//! |---|---|
//! | `POST /debug/stall {"ms":0..=8000}` | the control turn waits that long after its next turn (an await, never a spin: in the single-core layout a spin at priority 31 would stop core 0 and the radio) |
//! | `POST /debug/hang` | the control turn never runs again (an await that never completes) |
//! | `POST /debug/panic [{"on":"control"}]` | panic in the HTTP task (default) or on the control turn; `custom_halt` resets |
//! | `POST /debug/deadline {"mode":"fixed"\|"moving"\|"off"}` | inject a link deadline into the control turn: `fixed` is one the tick never consumes (the `stuck` branch), `moving` one that follows the clock (the zero-wait cap) |
//! | `POST /debug/flash-churn {"period_ms":0\|20..=60000}` | the `config` task erases the last sector of the `spiffs` partition every period (the FS partition, whose first two sectors hold the session history; through the one flash owner; the sector comes from `nvs_map::find_scratch_sector`, which refuses a malformed or overlapping entry) |
//! | `POST /debug/config-delay {"ms":0..=120000}` | the `config` task waits that long before it observes each new snapshot (design D5 restart tests; above 60 s it wedges the task past the cap on a restart held by a factory reset), and the `otadata` mark waits that long between its erase and its write (task 10.1) |
//! | `POST /debug/history-hold {"ms":0..=5000}` | each step of the session history (the erase of a sector or the write of a row) and of the broker certificate logs `hooks: history <step> held` or `hooks: certificate <step> held` and waits that long before its flash call, already counted as in flight, so a restart can be asked while it runs (`m4-session-history` 3.1) |
//! | `POST /debug/ota-reset {"calls":0..=100000}` | reset the chip right after the Nth flash call of an update (counted from this request; `0` switches it off), logging the call class (`slot-erase`, `slot-write`, `slot-readback`, `otadata-erase`, `otadata-write`, `otadata-readback`, `restore-*`): a power cut between two calls (m1-ota task 3.5; a cut inside a call is not reproducible) |
//! | `POST /debug/ota-hold {"ms":0..=120000}` | the update's switch waits that long between the `otadata` erase and its write (a restart requested then must wait for the read-back; it does not slow the `config` task's other passes as `config-delay` does) |
//! | `POST /debug/ota-fail {"fail":["<class>",...]}` | each listed class of switch or restore call (`otadata-erase`, `otadata-write`, `otadata-readback`, `restore-erase`, `restore-readback`) fails once, at its next call, without running (`[]` disarms): the failed switch and the failed restore of m1-ota safety review 4.6 S1 |
//! | `POST /debug/ota-flip {"armed":0\|1}` | the next slot read-back of an update finds one byte of its sector buffer flipped after the write: the "Read-back mismatch" |
//! | `POST /debug/cache-lines {"lines":0..=255}` | the record map's read cache gets at most that many 512 B lines per map call (design D7; 255, the default, is no cap): a store under heap pressure, for the Off latency tests |
//! | `POST /debug/heap-leave {"bytes":0\|16384..=262144[,"ms":100..=120000]}` | hold heap in 1 KiB pieces until at most that many bytes (plus one piece) are free, or release it all (`0`): a store and requests at low heap, for the Off latency tests (design D7, D14). With `ms` it is released by itself that long after (a request may be refused at the level held: `m6-ap-memory` 2.1) |
//! | `POST /debug/heap-refuse {"nth":0..=64}` | the nth next allocation of `http::try_buffer` or `http::try_box_with` is refused, whoever asks, as without memory (`0`: none); its size is logged (`m6-language-packs` 3.3) |
//! | `POST /debug/flash-hold {"mode":"ipc"\|"rtc"\|"unheld"}` | how core 1 is kept off the flash (`flash.rs` module doc, bench diagnostics): `ipc` the built-in hold (default), `rtc` the first design's RTC stall (reproduces the 2026-12-12 hang), `unheld` reads with core 1 running |
//! | `POST /debug/join-restart-delay {"s":5..=300}` | the unattended restart after a setup join comes that long after the joins that follow instead of 300 s (`m1-setup-network` task 3.5, for L2 4.2 and 4.4) |
//! | `POST /debug/button {"hold_ms":0..=30000}` | only in the images without the board's button (404 on a classic ESP32 test image, which reads GPIO0): the simulated button is down until that long from now (`m4-physical-recovery` D1); the answer comes at once |
//! | `POST /debug/ap-window {"s":5..=300}` | the access point asked for from the board's button stays that long after the requests that follow instead of 300 s (`m4-physical-recovery` 2.2) |
//! | `POST /debug/network-lost {"s":0..=300}` | the `wifi` task finds its stored network out of range for that long, from up to 10 s after the request (`0` ends an outage): esp-emu cannot take its network away |
//! | `POST /debug/rfid {"badge":"<hex>"\|null,"reader":"ok"\|"failed"\|"stalled"}` | only in the images with the simulated reader (`rfid::sim`; 404 on a classic ESP32 test image, which has the real one): replaces what is in front of the reader and how it behaves. `badge` is a number of 4, 7 or 10 bytes in hex, absent or `null` for an empty field; `reader` is `ok` when absent, `failed` fails every poll as a stuck bus line does (with its 50 ms of blocking), `stalled` never ends the poll. The number is not logged and not echoed |
//! | `POST /debug/mqtt {"ack_delay_ms":0..=2000,"trace":0\|1}` | the MQTT task waits that long after each publish, as behind a broker that acknowledges late (`m3-mqtt-discovery` A23); with `trace` 1 it logs each publish's time (`mqtt: published in <us> us`) and each measurement message as it is decoded (`mqtt: decoded <payload>`) |
//! | `POST /debug/tls {"address":"<IPv4>","port":1..=65535,"host":"<name>","authority":0..=2,"send":0..=65536,"read":0..=65536}` | one connection of `tls.rs` to that address, verified as `host` against the authorities of that number (0 the four of the release, 1 the RSA root and 2 the P-384 root of `tests/l2/fixtures/tls/`); `send` bytes are sent, then `read` bytes read. MQTT gives its memory up first, as for an update. Answers once it is over with `{"error":null\|"<name>","reason":..,"signatures":..,"connect_ms":..,"handshake_ms":..,"exchange_ms":..,"sent":..,"received":..,"box":<bytes of the handshake's box>,"heap_before":..,"heap_low":<free while the box was held>,"heap_after":..,"stack":<main stack high water>,"stack_size":..,"second":<what a second `Memory::take` said while connected, "busy">\|null}`. 10 s to connect, 15 s for the handshake, 5 s for each write and for the flush, 10 s for each read, 60 s in all (`timeout`). 503 `busy` at once when the reply buffer is too small for the answer, as under low heap (`m6-tls-client` D11) |
//! | `POST /debug/update-site {"address":"<IPv4>","port":1..=65535,"authority":1\|2}` | the next downloads of an update go to that address, under that test authority of `/debug/tls`, until the restart. The name that is checked and the path stay those of the release (`m6-github-update` D9) |
//! | `POST /debug/stats-reset` | zero every worst-case figure |
//! | `GET /debug/stats` | the captive answers of the access point since boot (`captive.http` redirects chosen, `captive.dns` answers built; not reset), the longest join staging (`join.stage_worst_us`, its critical section, since boot), the memory of the access point's services (`ap.total`) and what they hold of it now (`ap.held`, `m6-ap-memory`), worst RAPI gap and round trip, worst `Slots::run` and `Applier::run`, worst snapshot age at serve time, stacks, heap, longest flash operation, parked write/erase calls with their core-1 turn waits (calls without a turn, longest wait) and parked reads (count, longest), the longest core-0 executor lag (`core0_lag_worst_us`, a 10 ms probe tick) and the longest time its thread was ready but off the CPU (`core0_wait_worst_us`, esp-rtos trace hooks), the longest store since the reset split into flash calls, D7 pacing, yields, the cache's own read service, preemption by other threads, failed attempts to hold core 1 and the rest, with its logical and flash reads and longest stretch without an await (`store_worst`, µs; every store's split is also logged), counters (`ops`, `reads`, `holds` and `hold_answer_sum_us` count since boot and are not reset: per-store figures are the differences of the `config: store` lines), WebSocket clients (the erase counters by partition are in `/api/v1/info`, every image) |
//! | `GET /debug/log[?after=<next>]` | the console ring of `m1-debug-console` (`logger.rs`, design D3) as `{"boot":"<8 hex>","next":<u32>,"dropped":<u32>,"restarted":<bool>,"text":"<lines>"}`: whole lines (`\n`-ended, JSON-escaped in `text`) from the oldest held, or from the cursor `after` (a `next` of an earlier answer; the ring's cursor rules: a cursor before the oldest line reads from it with `dropped`, one outside the ring or off a line start reads as `restarted`), as many as the reply buffer holds (about 1.9 KB escaped): read on with `after=<next>` until `text` is empty. The same lines a console subscription gets (Nova's targets, other crates at `Warn` and above), with the same boot identifier (the cursor's `boot` is not checked here) |
//! | `GET /debug/rng?bytes=1..=1024` | raw TRNG output (`application/octet-stream`), for m1-api-v1 8.2 |
//! | `GET /debug/noise?bytes=1..=98304` | that many pseudo-random bytes, written like an asset body (`write_all` of slices, so the per-kilobyte write bound of `http_socket.rs` applies): the size of a real UI bundle without one in the image (task 5.10) |
//!
//! Nothing here blocks the control turn: the control side only reads atomics. Counters are
//! `Relaxed` (figures, not synchronisation); 32-bit because the chips have no 64-bit atomics, so a
//! deadline injected as a time wraps after 49.7 days of uptime, which a test image never sees.

use core::cell::{Cell, RefCell};
use core::fmt::{self, Write as _};
use core::net::Ipv4Addr;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};

use api::console::{CONSOLE_LINE_MAX, PIECE, Piece, Start};
use api::error::ApiError;
use api::guard::MAX_BODY;
use api::render::Reply;
#[cfg(not(rfid_driver))]
use badge_reader::{BadgeNumber, MAX_NUMBER_BYTES};
use embassy_net::tcp::TcpSocket;
use embassy_net::{IpEndpoint, Stack};
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embedded_storage_async::nor_flash::{NorFlash, ReadNorFlash};
use log::{info, warn};
use pki_types::CertificateDer;
use tls_client::{LETS_ENCRYPT, TlsConnection, TlsError, Trust, TrustAnchor};

use alloc::boxed::Box;
use alloc::vec::Vec;
use nvs_map::{PARTITION_TABLE_LEN, PARTITION_TABLE_OFFSET, find_scratch_sector};

use crate::config_task::INSTALLER_AUTH;
use crate::mqtt;
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::shared::{CORE1_ALIVE, CORE1_WAKE, control_stats};
use crate::storage::Records;
use crate::tls;

/// Longest stall the route accepts (spec: at most 8000 ms).
const STALL_MAX_MS: u32 = 8000;
const CONFIG_DELAY_MAX_MS: u32 = 120_000;
/// Up to the 5 s that a restart keeps for such a step.
const HISTORY_HOLD_MAX_MS: u32 = 5000;
/// Shortest erase period: `ParkedFlash` spaces its operations by 20 ms anyway.
const CHURN_MIN_MS: u32 = 20;
const CHURN_MAX_MS: u32 = 60_000;
const RNG_MAX_BYTES: u32 = 1024;
/// `/debug/noise`: up to 96 KB, more than a real UI bundle (60 to 80 KB gzip).
const NOISE_MAX_BYTES: u32 = 96 * 1024;
/// How `http.rs` tells the `/debug/noise` answer from a rendered one (`assets::Payload::Noise`).
pub const NOISE_CONTENT_TYPE: &str = "application/x-nova-noise";
const SECTOR: u32 = 4096;

// Control-side requests (read by `control.rs`).
static STALL_MS: AtomicU32 = AtomicU32::new(0);
static HANG: AtomicBool = AtomicBool::new(false);
static PANIC_CONTROL: AtomicBool = AtomicBool::new(false);
const DEADLINE_OFF: u8 = 0;
const DEADLINE_FIXED: u8 = 1;
const DEADLINE_MOVING: u8 = 2;
static DEADLINE_MODE: AtomicU8 = AtomicU8::new(DEADLINE_OFF);
static DEADLINE_AT_MS: AtomicU32 = AtomicU32::new(0);
static MOVING_LOOKS: AtomicU32 = AtomicU32::new(0);

/// `/debug/button`: the simulated button is down until then.
#[cfg(not(button_driver))]
static BUTTON_UNTIL_MS: AtomicU32 = AtomicU32::new(0);
#[cfg(not(button_driver))]
const BUTTON_HOLD_MAX_MS: u32 = 30_000;

/// The level of the simulated button.
#[cfg(not(button_driver))]
pub fn button_pressed() -> bool {
    now_ms() < BUTTON_UNTIL_MS.load(Relaxed)
}

/// `/debug/ap-window`, in seconds; 0: the 300 s of the release images.
static AP_WINDOW_S: AtomicU32 = AtomicU32::new(0);
const AP_WINDOW_MIN_S: u32 = 5;
const AP_WINDOW_MAX_S: u32 = 300;

/// The length of the access from the board for `WifiPolicy::set_ap_window_ms`.
pub fn ap_window_ms() -> u64 {
    match AP_WINDOW_S.load(Relaxed) {
        0 => config::wifi::AP_WINDOW_MS,
        s => u64::from(s) * 1000,
    }
}

/// `/debug/join-restart-delay`, in seconds; 0: the 300 s of the release images.
static JOIN_RESTART_DELAY_S: AtomicU32 = AtomicU32::new(0);
const JOIN_RESTART_DELAY_MIN_S: u32 = 5;
const JOIN_RESTART_DELAY_MAX_S: u32 = 300;

/// The delay of the unattended restart after a setup join (read by the `wifi` task).
pub fn join_restart_delay_ms() -> u64 {
    match JOIN_RESTART_DELAY_S.load(Relaxed) {
        0 => config::wifi::SETUP_RESTART_MS,
        s => u64::from(s) * 1000,
    }
}

/// `/debug/network-lost`, in seconds: what was asked for and not begun ([`NOT_ASKED`]: nothing), then
/// the end of the outage under way.
static NETWORK_LOST_S: AtomicU32 = AtomicU32::new(NOT_ASKED);
static NETWORK_BACK_MS: AtomicU32 = AtomicU32::new(0);
const NOT_ASKED: u32 = u32::MAX;
const NETWORK_LOST_MAX_S: u32 = 300;

/// Whether the stored network is out of range for the `wifi` task. An outage begins when that task
/// asks, up to 10 s after the request.
pub fn network_lost() -> bool {
    let asked = NETWORK_LOST_S.swap(NOT_ASKED, Relaxed);
    if asked != NOT_ASKED {
        NETWORK_BACK_MS.store(now_ms().saturating_add(asked * 1000), Relaxed);
    }
    now_ms() < NETWORK_BACK_MS.load(Relaxed)
}

// Config-side requests (read by `config_task.rs`).
static CONFIG_DELAY_MS: AtomicU32 = AtomicU32::new(0);
static CONFIG_OBSERVATIONS: AtomicU32 = AtomicU32::new(0);
static HISTORY_HOLD_MS: AtomicU32 = AtomicU32::new(0);
static OTA_RESET_AFTER: AtomicU32 = AtomicU32::new(0);
static OTA_CALLS: AtomicU32 = AtomicU32::new(0);
static OTA_HOLD_MS: AtomicU32 = AtomicU32::new(0);
static OTA_FLIP: AtomicBool = AtomicBool::new(false);
/// Captive answers of the access point since boot, not reset by `/debug/stats-reset` (task 3.5):
/// HTTP redirects chosen (`http.rs`; the write may still fail) and DNS answers sent (`ap_dhcp.rs`).
static CAPTIVE_HTTP: AtomicU32 = AtomicU32::new(0);
static CAPTIVE_DNS: AtomicU32 = AtomicU32::new(0);
/// The longest join staging since boot, in µs (`note_join_stage`).
static JOIN_STAGE_WORST_US: AtomicU32 = AtomicU32::new(0);
/// One bit per entry of [`OTA_FAIL_CLASSES`]: that call fails once.
static OTA_FAIL: AtomicU8 = AtomicU8::new(0);
/// The calls the `ota-fail` hook can fail, as `ota::call_class` names them.
const OTA_FAIL_CLASSES: [&str; 5] = [
    "otadata-erase",
    "otadata-write",
    "otadata-readback",
    "restore-erase",
    "restore-readback",
];
static CHURN_PERIOD_MS: AtomicU32 = AtomicU32::new(0);
static CHURN_NEXT_MS: AtomicU32 = AtomicU32::new(0);
static CHURN_ERASES: AtomicU32 = AtomicU32::new(0);
static CHURN_ERRORS: AtomicU32 = AtomicU32::new(0);
/// 0: not looked up yet; `NO_SECTOR`: there is no `spiffs` partition; else the flash offset.
static CHURN_SECTOR: AtomicU32 = AtomicU32::new(0);
const NO_SECTOR: u32 = u32::MAX;

// Figures (worst case since boot or the last reset).
static RAPI_RTT_WORST_MS: AtomicU32 = AtomicU32::new(0);
static SNAPSHOT_AGE_WORST_MS: AtomicU32 = AtomicU32::new(0);
static FLASH_WORST_US: AtomicU32 = AtomicU32::new(0);
// Task 7.2: parked write and erase calls (per park) and their core-1 turn waits, parked reads.
static FLASH_OPS: AtomicU32 = AtomicU32::new(0);
static FLASH_OPS_WITHOUT_TURN: AtomicU32 = AtomicU32::new(0);
static FLASH_TURN_WAIT_WORST_US: AtomicU32 = AtomicU32::new(0);
static FLASH_READS: AtomicU32 = AtomicU32::new(0);
static FLASH_READ_WORST_US: AtomicU32 = AtomicU32::new(0);
/// Most read cache lines per map call (`/debug/cache-lines`; `u8::MAX`: no cap).
static CACHE_LINES_CAP: AtomicU8 = AtomicU8::new(u8::MAX);
/// Lowest free heap the read cache saw when it asked for heap (`u32::MAX`: never asked).
static CACHE_HEAP_FREE_WORST: AtomicU32 = AtomicU32::new(u32::MAX);
/// Heap held by `/debug/heap-leave`, in `EATEN_PIECE` pieces (at most `EATEN_MAX_PIECES`).
static EATEN: Mutex<CS, RefCell<Vec<Vec<u8>>>> = Mutex::new(RefCell::new(Vec::new()));
const EATEN_PIECE: usize = 1024;
const EATEN_MAX_PIECES: usize = 256;
const HEAP_LEAVE_MIN: u32 = 16 * 1024;
const HEAP_LEAVE_MAX: u32 = 256 * 1024;
/// `/debug/heap-refuse`: which of the next guarded allocations is refused; 0: none.
static REFUSED_NTH: AtomicU32 = AtomicU32::new(0);

/// Whether the guarded allocation of `bytes` that comes now is the one to refuse.
pub fn refuses(bytes: usize) -> bool {
    let refused = REFUSED_NTH.try_update(Relaxed, Relaxed, |nth| nth.checked_sub(1)) == Ok(1);
    if refused {
        warn!("hooks: allocation of {} B refused", bytes);
    }
    refused
}

/// When the heap of `/debug/heap-leave` is released by itself; 0: not.
static EATEN_UNTIL_MS: AtomicU32 = AtomicU32::new(0);
const HEAP_LEAVE_MS_MIN: u32 = 100;
const HEAP_LEAVE_MS_MAX: u32 = 120_000;
/// Longest delay of a due core-0 timer (`heap::heap_task`'s 10 ms tick): how long the core-0
/// executor ran one task without yielding.
static CORE0_LAG_WORST_US: AtomicU32 = AtomicU32::new(0);
/// Flash calls made with core 1 held, those that needed more than one request, the refused ones,
/// and the longest time core 1 took to answer a request (`flash::exclusive`, design D7).
static FLASH_HOLDS: AtomicU32 = AtomicU32::new(0);
static FLASH_HOLDS_RETRIED: AtomicU32 = AtomicU32::new(0);
static FLASH_HOLD_TIMEOUTS: AtomicU32 = AtomicU32::new(0);
static FLASH_HOLD_ANSWER_WORST_US: AtomicU32 = AtomicU32::new(0);
/// Sum of the answer times, in µs (with `holds`, the mean; m1-config D6 gate, task 9.4).
static FLASH_HOLD_ANSWER_SUM_US: AtomicU32 = AtomicU32::new(0);
/// Turns on which the `stuck` detector held a link deadline out of the wait.
pub static STUCK_TURNS: AtomicU32 = AtomicU32::new(0);
/// Times a run of zero-wait turns reached `ZERO_WAIT_CAP` and the turn waited 1 ms instead.
pub static ZERO_WAIT_CAPS: AtomicU32 = AtomicU32::new(0);

fn now_ms() -> u32 {
    u32::try_from(Instant::now().as_millis()).unwrap_or(u32::MAX)
}

fn clamp_u32(v: u64) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

// --- store timing (design D7, task 9.4 on silicon) ----------------------------------------------------

/// Running sums of the store in flight, in µs of `Instant` (wrapping), reset when a store begins.
/// Only the `config` task touches them (core 0, one store at a time), so plain loads and stores.
static ST_START: AtomicU32 = AtomicU32::new(0);
static ST_LOGICAL_READS: AtomicU32 = AtomicU32::new(0);
static ST_FLASH_READS_AT_START: AtomicU32 = AtomicU32::new(0);
static ST_READ_STARTED: AtomicU32 = AtomicU32::new(0);
/// Inside the map's read calls (lines, flash reads and yields included).
static ST_READ_US: AtomicU32 = AtomicU32::new(0);
/// Inside flash calls (`note_flash_op`): all of them, and the reads.
static ST_OP_US: AtomicU32 = AtomicU32::new(0);
static ST_READ_OP_US: AtomicU32 = AtomicU32::new(0);
static ST_YIELD_STARTED: AtomicU32 = AtomicU32::new(0);
static ST_YIELD_US: AtomicU32 = AtomicU32::new(0);
/// `ParkedFlash`'s D7 pacing awaits (spacing and core-1 turn).
static ST_PACED_STARTED: AtomicU32 = AtomicU32::new(0);
static ST_PACED_US: AtomicU32 = AtomicU32::new(0);
/// The last return from an await of the store, and the longest stretch without one.
static ST_RESUMED: AtomicU32 = AtomicU32::new(0);
static ST_STRETCH_US: AtomicU32 = AtomicU32::new(0);
/// The store runs a stretch (not awaiting), and is inside a read call: where `Trace` puts the
/// time the core-0 executor waited for the CPU (`ST_PREEMPT_US`, `ST_READ_PREEMPT_US`).
static ST_IN_STRETCH: AtomicBool = AtomicBool::new(false);
static ST_IN_READ: AtomicBool = AtomicBool::new(false);
static ST_PREEMPT_US: AtomicU32 = AtomicU32::new(0);
static ST_READ_PREEMPT_US: AtomicU32 = AtomicU32::new(0);
/// Failed attempts to hold core 1 (`flash::exclusive`: the attempt's spin and the retry gap),
/// in read calls or not, and their count.
static ST_HOLD_RETRY_US: AtomicU32 = AtomicU32::new(0);
static ST_READ_HOLD_RETRY_US: AtomicU32 = AtomicU32::new(0);
static ST_HOLD_RETRIES: AtomicU32 = AtomicU32::new(0);

/// One store's time, split (`/debug/stats` `flash.store_worst`, the longest since the last reset).
#[derive(Clone, Copy, Default)]
struct StoreTiming {
    total_us: u32,
    flash_op_us: u32,
    paced_wait_us: u32,
    yield_us: u32,
    /// Read calls less their flash reads and yields: the cache's own service.
    cache_read_us: u32,
    /// Time the core-0 executor was ready but off the CPU (other esp-rtos threads), in read
    /// calls or not; taken out of `cache_read_us` and `other_us`. Interrupts are not in it.
    preempted_us: u32,
    /// Failed attempts to hold core 1 before a flash call (spin and retry gap), outside the
    /// call's own time; taken out of `cache_read_us` and `other_us` too.
    hold_retry_us: u32,
    hold_retries: u32,
    /// The rest: `sequential-storage`'s own work, the `config` task's, and interrupts.
    other_us: u32,
    logical_reads: u32,
    flash_reads: u32,
    stretch_worst_us: u32,
}

static STORE_WORST: Mutex<CS, Cell<StoreTiming>> = Mutex::new(Cell::new(StoreTiming {
    total_us: 0,
    flash_op_us: 0,
    paced_wait_us: 0,
    yield_us: 0,
    cache_read_us: 0,
    preempted_us: 0,
    hold_retry_us: 0,
    hold_retries: 0,
    other_us: 0,
    logical_reads: 0,
    flash_reads: 0,
    stretch_worst_us: 0,
}));

fn now_us() -> u32 {
    // Truncated: every use is a wrapping difference over less than 71 minutes.
    Instant::now().as_micros() as u32
}

fn add(sum: &AtomicU32, us: u32) {
    sum.store(sum.load(Relaxed).wrapping_add(us), Relaxed);
}

/// An await of the store may pend at `now`: the stretch since the last resume ends.
fn stretch_ends(now: u32) {
    ST_IN_STRETCH.store(false, Relaxed);
    let stretch = now.wrapping_sub(ST_RESUMED.load(Relaxed));
    ST_STRETCH_US.fetch_max(stretch, Relaxed);
}

/// An await of the store returned at `now`: a stretch begins.
fn resumed(now: u32) {
    ST_RESUMED.store(now, Relaxed);
    ST_IN_STRETCH.store(true, Relaxed);
}

/// The map's probe (`RecordMap::set_cache_probe`): every read call and yield of a store.
pub fn cache_probe(point: nvs_map::Probe) {
    let now = now_us();
    match point {
        nvs_map::Probe::ReadBegins => {
            ST_READ_STARTED.store(now, Relaxed);
            ST_IN_READ.store(true, Relaxed);
            add(&ST_LOGICAL_READS, 1);
        }
        nvs_map::Probe::ReadEnds => {
            ST_IN_READ.store(false, Relaxed);
            add(&ST_READ_US, now.wrapping_sub(ST_READ_STARTED.load(Relaxed)));
        }
        nvs_map::Probe::YieldBegins => {
            stretch_ends(now);
            ST_YIELD_STARTED.store(now, Relaxed);
        }
        nvs_map::Probe::YieldEnds => {
            add(
                &ST_YIELD_US,
                now.wrapping_sub(ST_YIELD_STARTED.load(Relaxed)),
            );
            resumed(now);
        }
    }
}

/// `ParkedFlash` starts (`true`) or ends a D7 pacing await (spacing, core-1 turn).
pub fn note_paced(begins: bool) {
    let now = now_us();
    if begins {
        stretch_ends(now);
        ST_PACED_STARTED.store(now, Relaxed);
    } else {
        add(
            &ST_PACED_US,
            now.wrapping_sub(ST_PACED_STARTED.load(Relaxed)),
        );
        resumed(now);
    }
}

fn store_timing_begins() {
    let now = now_us();
    for sum in [
        &ST_LOGICAL_READS,
        &ST_READ_US,
        &ST_OP_US,
        &ST_READ_OP_US,
        &ST_YIELD_US,
        &ST_PACED_US,
        &ST_STRETCH_US,
        &ST_PREEMPT_US,
        &ST_READ_PREEMPT_US,
        &ST_HOLD_RETRY_US,
        &ST_READ_HOLD_RETRY_US,
        &ST_HOLD_RETRIES,
    ] {
        sum.store(0, Relaxed);
    }
    ST_START.store(now, Relaxed);
    resumed(now);
    ST_FLASH_READS_AT_START.store(FLASH_READS.load(Relaxed), Relaxed);
}

fn store_timing_ends() -> StoreTiming {
    let now = now_us();
    stretch_ends(now);
    let total_us = now.wrapping_sub(ST_START.load(Relaxed));
    let (op, yielded, paced) = (
        ST_OP_US.load(Relaxed),
        ST_YIELD_US.load(Relaxed),
        ST_PACED_US.load(Relaxed),
    );
    let read_preempted = ST_READ_PREEMPT_US.load(Relaxed);
    let preempted_us = read_preempted.saturating_add(ST_PREEMPT_US.load(Relaxed));
    let read_retried = ST_READ_HOLD_RETRY_US.load(Relaxed);
    let hold_retry_us = read_retried.saturating_add(ST_HOLD_RETRY_US.load(Relaxed));
    let cache_read_us = ST_READ_US
        .load(Relaxed)
        .saturating_sub(ST_READ_OP_US.load(Relaxed))
        .saturating_sub(yielded)
        .saturating_sub(read_preempted)
        .saturating_sub(read_retried);
    let timing = StoreTiming {
        total_us,
        flash_op_us: op,
        paced_wait_us: paced,
        yield_us: yielded,
        cache_read_us,
        preempted_us,
        hold_retry_us,
        hold_retries: ST_HOLD_RETRIES.load(Relaxed),
        other_us: total_us
            .saturating_sub(op)
            .saturating_sub(paced)
            .saturating_sub(yielded)
            .saturating_sub(cache_read_us)
            .saturating_sub(preempted_us)
            .saturating_sub(hold_retry_us),
        logical_reads: ST_LOGICAL_READS.load(Relaxed),
        flash_reads: FLASH_READS
            .load(Relaxed)
            .wrapping_sub(ST_FLASH_READS_AT_START.load(Relaxed)),
        stretch_worst_us: ST_STRETCH_US.load(Relaxed),
    };
    STORE_WORST.lock(|worst| {
        if timing.total_us >= worst.get().total_us {
            worst.set(timing);
        }
    });
    timing
}

// --- control side ------------------------------------------------------------------------------------

/// What the control turn does at its step 9 (design D4).
pub enum Control {
    Stall(u64),
    Hang,
    Panic,
}

/// Taken once per request; the control turn acts on it.
pub fn control_request() -> Option<Control> {
    if PANIC_CONTROL.swap(false, Relaxed) {
        return Some(Control::Panic);
    }
    if HANG.load(Relaxed) {
        return Some(Control::Hang);
    }
    match STALL_MS.swap(0, Relaxed) {
        0 => None,
        ms => Some(Control::Stall(u64::from(ms))),
    }
}

/// The link deadline the control turn plans its wait with: the real one, or the earlier of it and the
/// injected one. `fixed` stays where it was injected (never consumed by a tick, which only looks at
/// the clock). `moving` is due on every look and never the same twice in a row (`now - 1`, then
/// `now - 5000`, ...), which is what a deadline that follows the clock looks like to the `stuck`
/// detector (it compares one turn's deadline with the next one's); the clock itself would not do in
/// an emulator, where a turn takes less than a millisecond and so repeats the same value, and a
/// step of 1 ms can repeat the one before it.
pub fn inject_deadline(real: Option<u64>, now: u64) -> Option<u64> {
    let injected = match DEADLINE_MODE.load(Relaxed) {
        DEADLINE_FIXED => u64::from(DEADLINE_AT_MS.load(Relaxed)),
        DEADLINE_MOVING => now.saturating_sub(match MOVING_LOOKS.fetch_add(1, Relaxed) & 1 {
            0 => 1,
            _ => 5000,
        }),
        _ => return real,
    };
    Some(real.map_or(injected, |r| r.min(injected)))
}

/// A reply matched the frame in flight: its round trip as the control turn saw it.
pub fn note_rapi_round_trip(ms: u64) {
    RAPI_RTT_WORST_MS.fetch_max(clamp_u32(ms), Relaxed);
}

/// A log-scale histogram of microsecond figures: two buckets per octave (1, 2, 3, 4-5, 6-7, 8-11, ...)
/// up to about 1 s, the last one open. 40 words each, no samples kept, so the classic test image pays
/// a few hundred bytes of `.bss` (task 5.4). A percentile is the upper edge of its bucket, never above
/// the exact maximum, so it overstates by at most 41 %.
struct Hist {
    counts: [AtomicU32; HIST_BUCKETS],
    max: AtomicU32,
}

const HIST_BUCKETS: usize = 40;

impl Hist {
    const fn new() -> Self {
        Self {
            counts: [const { AtomicU32::new(0) }; HIST_BUCKETS],
            max: AtomicU32::new(0),
        }
    }

    /// First value of bucket `i`: 0, 1, 2, 3, 4, 6, 8, 12, 16, ...
    fn lower_us(i: usize) -> u64 {
        match i {
            0 | 1 => i as u64,
            _ => (2 + (i as u64 & 1)) << (i / 2 - 1),
        }
    }

    fn bucket(us: u32) -> usize {
        let i = match us {
            0 | 1 => us as usize,
            _ => {
                let octave = 31 - us.leading_zeros();
                2 * octave as usize + ((us >> (octave - 1)) & 1) as usize
            }
        };
        i.min(HIST_BUCKETS - 1)
    }

    fn add(&self, us: u32) {
        if let Some(count) = self.counts.get(Self::bucket(us)) {
            count.fetch_add(1, Relaxed);
        }
        self.max.fetch_max(us, Relaxed);
    }

    fn reset(&self) {
        for count in &self.counts {
            count.store(0, Relaxed);
        }
        self.max.store(0, Relaxed);
    }

    /// The figure that `per_mille` thousandths of the samples are at or below (0 when empty).
    fn percentile_us(&self, per_mille: u32) -> u32 {
        let total: u32 = self.counts.iter().map(|c| c.load(Relaxed)).sum();
        let rank = (u64::from(total) * u64::from(per_mille))
            .div_ceil(1000)
            .max(1);
        let mut seen = 0u64;
        for (i, count) in self.counts.iter().enumerate() {
            seen += u64::from(count.load(Relaxed));
            if seen >= rank {
                let upper = Self::lower_us(i + 1).saturating_sub(1);
                return clamp_u32(upper).min(self.max.load(Relaxed));
            }
        }
        0
    }

    fn write(&self, o: &mut Out) -> fmt::Result {
        write!(
            o,
            "{{\"p50\":{},\"p99\":{},\"max\":{}}}",
            self.percentile_us(500),
            self.percentile_us(990),
            self.max.load(Relaxed)
        )
    }
}

// Task 5.4, command path latency in microseconds (the handler notes them after its wake).
static SUBMIT_TO_ANSWER: Hist = Hist::new();
static APPLY_TO_WAKE: Hist = Hist::new();
static SIGNAL_TO_WAKE: Hist = Hist::new();
/// Commands answered on their own wake, and those answered at the deadline (no wake seen).
static COMMANDS_WOKEN: AtomicU32 = AtomicU32::new(0);
static COMMANDS_AT_DEADLINE: AtomicU32 = AtomicU32::new(0);

/// A routed command was answered (`command_path::submit`): `started` is its submit, `woke_at` the
/// moment its `select` returned, `woken` whether that was its own `REPLY_WAKE` (else the deadline).
/// Core 1 stamped the slot's run and signal times before it signalled, so on a wake they are this
/// ticket's.
pub fn note_command(slot: usize, woken: bool, started: Instant, woke_at: Instant) {
    if !woken {
        COMMANDS_AT_DEADLINE.fetch_add(1, Relaxed);
        return;
    }
    COMMANDS_WOKEN.fetch_add(1, Relaxed);
    let since = |stamps: &[AtomicU32]| {
        let stamp = stamps.get(slot).map_or(0, |s| s.load(Relaxed));
        (woke_at.as_micros() as u32).wrapping_sub(stamp)
    };
    APPLY_TO_WAKE.add(since(&control_stats::RUN_AT_US));
    SIGNAL_TO_WAKE.add(since(&control_stats::SIGNAL_AT_US));
    SUBMIT_TO_ANSWER.add(clamp_u32(
        Instant::now().duration_since(started).as_micros(),
    ));
}

/// The access point chose a captive redirect for a request (`http.rs`, task 3.2).
pub fn note_captive_http_answer() {
    CAPTIVE_HTTP.fetch_add(1, Relaxed);
}

/// The access point's DNS loop built an answer (`ap_dhcp.rs`, task 3.1).
pub fn note_captive_dns_answer() {
    CAPTIVE_DNS.fetch_add(1, Relaxed);
}

/// One join staging, in µs (`wifi/join_run.rs`, `m1-setup-network` design D8): its critical
/// section, the longest since boot in `/debug/stats` `join.stage_worst_us`.
pub fn note_join_stage(us: u64) {
    JOIN_STAGE_WORST_US.fetch_max(clamp_u32(us), Relaxed);
}

/// A state document was served from a snapshot read at `read_at_ms`.
pub fn note_snapshot_age(now_ms: u64, read_at_ms: u64) {
    SNAPSHOT_AGE_WORST_MS.fetch_max(clamp_u32(now_ms.saturating_sub(read_at_ms)), Relaxed);
}

/// One flash call (read, program or erase, critical section included).
pub fn note_flash_op(took: Duration, read: bool) {
    let us = clamp_u32(took.as_micros());
    FLASH_WORST_US.fetch_max(us, Relaxed);
    add(&ST_OP_US, us);
    if read {
        add(&ST_READ_OP_US, us);
        FLASH_READS.fetch_add(1, Relaxed);
        FLASH_READ_WORST_US.fetch_max(us, Relaxed);
    }
}

/// The read cache asks for `more` bytes holding `held` of lines, `free` bytes free: records the
/// free heap and refuses a line past the `/debug/cache-lines` cap (`storage::cache_admit`).
pub fn cache_admit(free: usize, held: usize, more: usize) -> bool {
    CACHE_HEAP_FREE_WORST.fetch_min(u32::try_from(free).unwrap_or(u32::MAX), Relaxed);
    let cap = usize::from(CACHE_LINES_CAP.load(Relaxed));
    more != nvs_map::CACHE_LINE
        || cap == usize::from(u8::MAX)
        || held + more <= cap * nvs_map::CACHE_LINE
}

/// A computation of a handshake is above it, a store's flash calls are below.
const CORE0_HELD_LOGGED: Duration = Duration::from_millis(100);

/// How late the core-0 probe tick ran (`heap::heap_task`). The tick runs on the core-0 executor's
/// thread: the thread core 0 runs now is that thread, for `Trace`.
pub fn note_core0_lag(late: Duration) {
    CORE0_LAG_WORST_US.fetch_max(clamp_u32(late.as_micros()), Relaxed);
    if late >= CORE0_HELD_LOGGED {
        info!("hooks: core 0 held for {} ms", late.as_millis());
    }
    let running = RUNNING[0].load(Relaxed);
    if running != 0 {
        let _ = MAIN0.compare_exchange(0, running, Relaxed, Relaxed);
    }
}

// --- core-0 preemption (esp-rtos trace hooks) --------------------------------------------------------

/// The core-0 executor's thread (its trace id, 0 until the probe tick learnt it).
static MAIN0: AtomicU32 = AtomicU32::new(0);
/// The thread each core runs (trace id; 0: idle, or not seen yet).
static RUNNING: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
/// The core-0 executor's thread is ready (not blocked), and since when it waits for the CPU
/// (µs of `esp_hal::time::Instant`, at least 1; 0: it runs, or it is blocked).
static MAIN0_READY: AtomicBool = AtomicBool::new(true);
static MAIN0_WAITS_SINCE: AtomicU32 = AtomicU32::new(0);
/// The longest such wait since the reset (`/debug/stats` `flash.core0_wait_worst_us`), when it
/// ended (ms of uptime), and who ran during it: the thread with the longest single run (its
/// index in `THREADS`, `u32::MAX` if none or unknown), that run, and the time all threads ran.
static CORE0_WAIT_WORST_US: AtomicU32 = AtomicU32::new(0);
static CORE0_WAIT_WORST_AT_MS: AtomicU32 = AtomicU32::new(0);
static CORE0_WAIT_WORST_THREAD: AtomicU32 = AtomicU32::new(u32::MAX);
static CORE0_WAIT_WORST_RUN_US: AtomicU32 = AtomicU32::new(0);
static CORE0_WAIT_WORST_RAN_US: AtomicU32 = AtomicU32::new(0);
/// The wait in progress: the thread core 0 runs since when, the longest run so far and its
/// thread, and the time threads ran (the rest of the wait: interrupts, the scheduler, idle).
static WAIT_RUN_SINCE: AtomicU32 = AtomicU32::new(0);
static WAIT_LONGEST_US: AtomicU32 = AtomicU32::new(0);
static WAIT_LONGEST_ID: AtomicU32 = AtomicU32::new(0);
static WAIT_RAN_US: AtomicU32 = AtomicU32::new(0);
/// Threads in the order esp-rtos created them (trace id, and ms of uptime at creation), so a
/// thread of `/debug/stats` can be told by when it started (the boot log: esp-radio, Wi-Fi).
const THREAD_SLOTS: usize = 12;
static THREADS: [AtomicU32; THREAD_SLOTS] = [const { AtomicU32::new(0) }; THREAD_SLOTS];
static THREADS_CREATED_MS: [AtomicU32; THREAD_SLOTS] = [const { AtomicU32::new(0) }; THREAD_SLOTS];
static THREADS_SEEN: AtomicU32 = AtomicU32::new(0);

/// The `/debug/stats` `core0_wait` object: the worst wait and the thread that ran longest in it
/// (`thread`: its creation index, -1 if none; the table is logged, `log_threads`).
fn write_core0_wait(o: &mut impl fmt::Write) -> fmt::Result {
    let index = CORE0_WAIT_WORST_THREAD.load(Relaxed) as usize;
    let (id, created_ms) = match (THREADS.get(index), THREADS_CREATED_MS.get(index)) {
        (Some(id), Some(at)) => (i64::from(id.load(Relaxed)), i64::from(at.load(Relaxed))),
        _ => (-1, -1),
    };
    write!(
        o,
        "{{\"us\":{},\"at_ms\":{},\"thread\":{},\"thread_id\":{id},\"thread_created_ms\":{created_ms},\"longest_run_us\":{},\"threads_ran_us\":{}}}",
        CORE0_WAIT_WORST_US.load(Relaxed),
        CORE0_WAIT_WORST_AT_MS.load(Relaxed),
        if id < 0 { -1 } else { index as i64 },
        CORE0_WAIT_WORST_RUN_US.load(Relaxed),
        CORE0_WAIT_WORST_RAN_US.load(Relaxed),
    )
}

/// Log the esp-rtos threads in creation order once more were created (`heap::heap_task`, every
/// 10 s): index, trace id, ms of uptime at creation; the boot log around that time names them.
pub fn log_threads() {
    static LOGGED: AtomicU32 = AtomicU32::new(0);
    let seen = THREADS_SEEN.load(Relaxed);
    if LOGGED.swap(seen, Relaxed) == seen {
        return;
    }
    for (i, (id, at)) in THREADS
        .iter()
        .zip(&THREADS_CREATED_MS)
        .take(seen as usize)
        .enumerate()
    {
        info!(
            "rtos thread {i}: id {:#x} created at {} ms",
            id.load(Relaxed),
            at.load(Relaxed)
        );
    }
    if seen as usize > THREAD_SLOTS {
        info!("rtos threads: {seen} created, the first {THREAD_SLOTS} listed");
    }
}

/// A wait of the core-0 executor's thread begins at `now`.
fn wait_begins(now: u32) {
    MAIN0_WAITS_SINCE.store(now, Relaxed);
    for figure in [&WAIT_LONGEST_US, &WAIT_LONGEST_ID, &WAIT_RAN_US] {
        figure.store(0, Relaxed);
    }
}

fn trace_now_us() -> u32 {
    // Truncated like `now_us`: only differences of less than 71 minutes.
    (esp_hal::time::Instant::now()
        .duration_since_epoch()
        .as_micros() as u32)
        .max(1)
}

/// esp-rtos's scheduler calls these on every thread switch (interrupts off, either core): they
/// time how long the core-0 executor's thread was ready but off the CPU, the preemption by the
/// radio and other threads that `/debug/stats` adds to a store's split and to `core0_lag`.
struct Trace;
rtos_trace::global_trace!(Trace);

impl rtos_trace::RtosTrace for Trace {
    fn task_exec_begin(id: u32) {
        let core = esp_hal::system::Cpu::current() as usize;
        if let Some(running) = RUNNING.get(core) {
            running.store(id, Relaxed);
        }
        if core != 0 {
            return;
        }
        let now = trace_now_us();
        if id != MAIN0.load(Relaxed) {
            WAIT_RUN_SINCE.store(now, Relaxed);
            return;
        }
        let since = MAIN0_WAITS_SINCE.swap(0, Relaxed);
        if since == 0 {
            return;
        }
        let waited = now.wrapping_sub(since);
        if waited > CORE0_WAIT_WORST_US.load(Relaxed) {
            CORE0_WAIT_WORST_US.store(waited, Relaxed);
            CORE0_WAIT_WORST_AT_MS.store(now / 1000, Relaxed);
            let longest = WAIT_LONGEST_ID.load(Relaxed);
            let index = THREADS.iter().position(|t| t.load(Relaxed) == longest);
            let index = index
                .filter(|_| longest != 0)
                .map_or(u32::MAX, |i| i as u32);
            CORE0_WAIT_WORST_THREAD.store(index, Relaxed);
            CORE0_WAIT_WORST_RUN_US.store(WAIT_LONGEST_US.load(Relaxed), Relaxed);
            CORE0_WAIT_WORST_RAN_US.store(WAIT_RAN_US.load(Relaxed), Relaxed);
        }
        // The store cannot await while its thread is off the CPU: it resumes in the same stretch.
        if ST_IN_STRETCH.load(Relaxed) {
            let sum = if ST_IN_READ.load(Relaxed) {
                &ST_READ_PREEMPT_US
            } else {
                &ST_PREEMPT_US
            };
            sum.fetch_add(waited, Relaxed);
        }
    }

    fn task_exec_end() {
        let core = esp_hal::system::Cpu::current() as usize;
        let ended = RUNNING.get(core).map_or(0, |r| r.swap(0, Relaxed));
        if core != 0 || ended == 0 {
            return;
        }
        let now = trace_now_us();
        if ended == MAIN0.load(Relaxed) {
            if MAIN0_READY.load(Relaxed) {
                wait_begins(now);
            }
        } else if MAIN0_WAITS_SINCE.load(Relaxed) != 0 {
            // Another thread ran while the executor's thread waited.
            let run = now.wrapping_sub(WAIT_RUN_SINCE.load(Relaxed));
            WAIT_RAN_US.fetch_add(run, Relaxed);
            if run > WAIT_LONGEST_US.load(Relaxed) {
                WAIT_LONGEST_US.store(run, Relaxed);
                WAIT_LONGEST_ID.store(ended, Relaxed);
            }
        }
    }

    fn task_ready_begin(id: u32) {
        let main = MAIN0.load(Relaxed);
        if main != 0 && id == main {
            MAIN0_READY.store(true, Relaxed);
            if RUNNING[0].load(Relaxed) != id {
                wait_begins(trace_now_us());
            }
        }
    }

    fn task_ready_end(id: u32) {
        let main = MAIN0.load(Relaxed);
        if main != 0 && id == main {
            MAIN0_READY.store(false, Relaxed);
            MAIN0_WAITS_SINCE.store(0, Relaxed);
        }
    }

    fn start() {}
    fn stop() {}
    fn task_new(id: u32) {
        let slot = THREADS_SEEN.fetch_add(1, Relaxed) as usize;
        if let (Some(thread), Some(at)) = (THREADS.get(slot), THREADS_CREATED_MS.get(slot)) {
            thread.store(id, Relaxed);
            at.store(trace_now_us() / 1000, Relaxed);
        }
    }
    fn task_send_info(_: u32, _: rtos_trace::TaskInfo) {}
    fn task_new_stackless(_: u32, _: &'static str, _: u32) {}
    fn task_terminate(_: u32) {}
    fn system_idle() {}
    fn isr_enter() {}
    fn isr_exit() {}
    fn isr_exit_to_scheduler() {}
    fn name_marker(_: u32, _: &'static str) {}
    fn marker(_: u32) {}
    fn marker_begin(_: u32) {}
    fn marker_end(_: u32) {}
}

/// One flash call made with core 1 held: how long core 1 took to answer, and how many requests
/// before it went unanswered.
pub fn note_hold(answered: Duration, retries: u32) {
    FLASH_HOLDS.fetch_add(1, Relaxed);
    if retries > 0 {
        FLASH_HOLDS_RETRIED.fetch_add(1, Relaxed);
    }
    let us = clamp_u32(answered.as_micros());
    FLASH_HOLD_ANSWER_WORST_US.fetch_max(us, Relaxed);
    FLASH_HOLD_ANSWER_SUM_US.fetch_add(us, Relaxed);
}

/// One failed attempt to hold core 1 before a flash call, and its retry gap (`flash::exclusive`):
/// in the store split apart from the cache's read service and the rest.
pub fn note_hold_retry(took: Duration) {
    let us = clamp_u32(took.as_micros());
    let sum = if ST_IN_READ.load(Relaxed) {
        &ST_READ_HOLD_RETRY_US
    } else {
        &ST_HOLD_RETRY_US
    };
    add(sum, us);
    add(&ST_HOLD_RETRIES, 1);
}

/// A flash call refused because core 1 was not held in time.
pub fn note_hold_timeout() {
    FLASH_HOLD_TIMEOUTS.fetch_add(1, Relaxed);
}

/// The core-1 turn wait before one write or erase call (`turned`: the counter moved).
pub fn note_turn_wait(took: Duration, turned: bool) {
    FLASH_OPS.fetch_add(1, Relaxed);
    if !turned {
        FLASH_OPS_WITHOUT_TURN.fetch_add(1, Relaxed);
    }
    FLASH_TURN_WAIT_WORST_US.fetch_max(clamp_u32(took.as_micros()), Relaxed);
}

// --- config side -------------------------------------------------------------------------------------

/// The last snapshot the `config` task observed had mode Off.
static OBSERVED_OFF: AtomicBool = AtomicBool::new(false);

/// Logs the snapshot that first shows mode Off, with the time its turn read the state (the Off was
/// applied in that turn or before): the start of m1-config D6 "Off stored within 1000 ms", whose
/// end is the `config: UserStored` line (task 7.2).
pub fn note_observed_mode(snapshot: &api::state::Snapshot) {
    let off = snapshot.state.settings.mode == evse_core::charger::Mode::Off;
    let was_off = OBSERVED_OFF.swap(off, Relaxed);
    if off && !was_off {
        info!(
            "config: observed mode Off, read by the control turn at {} ms",
            snapshot.read_at_ms
        );
    }
}

/// One configuration `Op` on the flash, logged before (`done: None`) and after it with the running
/// counts of parked write and erase calls, parked reads and `nvs` sector erases: the differences
/// and the two log times are the store's operations and duration (task 7.2: the worst store with
/// garbage collection against m1-config D6, and the wear per write). Two lines rather than a
/// probe kept across the store's `.await`, which would grow the `config` task's static future.
pub fn note_store(key: config::RecordKey, done: Option<bool>) {
    let (calls, reads, erases) = (
        FLASH_OPS.load(Relaxed),
        FLASH_READS.load(Relaxed),
        crate::flash::erases().nvs,
    );
    match done {
        None => {
            store_timing_begins();
            info!("config: store {key:?} begins: calls {calls} reads {reads} nvs erases {erases}")
        }
        Some(ok) => {
            let t = store_timing_ends();
            info!("config: store {key:?} ok={ok}: calls {calls} reads {reads} nvs erases {erases}");
            info!(
                "config: store {key:?} timing us: total {} flash ops {} paced {} yields {} cache reads {} preempted {} hold retries {} ({}) other {}; logical reads {}, flash reads {}, longest stretch {}",
                t.total_us,
                t.flash_op_us,
                t.paced_wait_us,
                t.yield_us,
                t.cache_read_us,
                t.preempted_us,
                t.hold_retry_us,
                t.hold_retries,
                t.other_us,
                t.logical_reads,
                t.flash_reads,
                t.stretch_worst_us
            );
        }
    }
}

/// The `config` task calls this before each snapshot observation: it waits the configured delay,
/// then counts the observation.
pub async fn before_observation() {
    match CONFIG_DELAY_MS.load(Relaxed) {
        0 => {}
        ms => Timer::after(Duration::from_millis(u64::from(ms))).await,
    }
    CONFIG_OBSERVATIONS.fetch_add(1, Relaxed);
}

/// The `config` task calls this before the flash call of a step of the session history: the
/// `history-hold` time (the log line is the L2 test's trigger).
pub async fn before_history_step(op: &config::HistoryOp) {
    let ms = HISTORY_HOLD_MS.load(Relaxed);
    if ms != 0 {
        info!("hooks: history {op:?} held {ms} ms");
        Timer::after(Duration::from_millis(u64::from(ms))).await;
    }
}

/// The same for a step of the broker certificate (`m6-mqtt-tls` 1.4), named without its content.
pub async fn before_certificate_step(op: &config::CertificateOp) {
    use config::CertificateOp as Op;
    let ms = HISTORY_HOLD_MS.load(Relaxed);
    if ms != 0 {
        let step = match op {
            Op::Erase { .. } => "erase",
            Op::Write(_) => "write",
            Op::Verify(_) => "verify",
            Op::Mark => "mark",
            Op::Check => "check",
        };
        info!("hooks: certificate {step} held {ms} ms");
        Timer::after(Duration::from_millis(u64::from(ms))).await;
    }
}

/// The `otadata` mark, between its erase and its write: the `config-delay` time, so a restart can be
/// requested while the entry is blank (task 10.1; the line is the L2 test's trigger).
pub async fn after_otadata_erase() {
    let ms = CONFIG_DELAY_MS.load(Relaxed);
    if ms != 0 {
        info!("hooks: otadata erased, the mark waits {ms} ms before its write");
        Timer::after(Duration::from_millis(u64::from(ms))).await;
    }
}

/// The update's switch, right after its `otadata` erase: waits the `ota-hold` time, so a restart can be
/// requested while the entry is blank (the log line is the L2 test's trigger).
pub async fn after_switch_erase() {
    let ms = OTA_HOLD_MS.load(Relaxed);
    if ms != 0 {
        info!("hooks: otadata erased by the switch, waiting {ms} ms before its write");
        Timer::after(Duration::from_millis(u64::from(ms))).await;
    }
}

/// The `config` task calls this after each flash call of an update: the `ota-reset` hook resets the
/// chip once the set number of calls has run (the console gets a moment to drain first).
pub async fn after_ota_call(label: &str, ok: bool) {
    let n = OTA_CALLS.fetch_add(1, Relaxed).saturating_add(1);
    let at = OTA_RESET_AFTER.load(Relaxed);
    if at != 0 && n >= at {
        warn!("hooks: OTA call {n} done ({label}, ok {ok}): resetting the chip as asked");
        Timer::after(Duration::from_millis(100)).await;
        esp_hal::system::software_reset();
    }
}

/// `true` once per arming of `class` by the `ota-fail` hook: the caller fails that call without
/// running it.
pub fn take_ota_fail(class: &str) -> bool {
    let Some(bit) = OTA_FAIL_CLASSES.iter().position(|c| *c == class) else {
        return false;
    };
    let mask = 1u8 << bit;
    let armed = OTA_FAIL.fetch_and(!mask, Relaxed) & mask != 0;
    if armed {
        warn!("hooks: OTA call {class} failed as asked, not run");
    }
    armed
}

/// `true` once after the `ota-flip` hook was armed: the caller flips a byte of the sector buffer.
pub fn take_ota_flip() -> bool {
    OTA_FLIP.swap(false, Relaxed)
}

/// When the `config` task must wake to churn the flash, if a period is set.
pub fn churn_deadline() -> Option<Instant> {
    (CHURN_PERIOD_MS.load(Relaxed) != 0)
        .then(|| Instant::from_millis(u64::from(CHURN_NEXT_MS.load(Relaxed))))
}

/// Erase the scratch sector once if the period has elapsed. Runs in the `config` task, the one
/// flash owner, through `ParkedFlash` (spacing, core-1 turn and parking as for a record write).
pub async fn churn_if_due(map: &mut Option<Records>) {
    let period = CHURN_PERIOD_MS.load(Relaxed);
    if period == 0 || now_ms() < CHURN_NEXT_MS.load(Relaxed) {
        return;
    }
    CHURN_NEXT_MS.store(now_ms().saturating_add(period), Relaxed);
    let Some(map) = map.as_mut() else {
        CHURN_ERRORS.fetch_add(1, Relaxed);
        return;
    };
    // The bypass of the record map is the point: the map must not see this partition.
    let flash = map.flash();
    let at = match CHURN_SECTOR.load(Relaxed) {
        0 => {
            let found = scratch_sector(flash).await.unwrap_or(NO_SECTOR);
            CHURN_SECTOR.store(found, Relaxed);
            if found == NO_SECTOR {
                warn!("hooks: no spiffs partition, flash churn has nothing to erase");
            } else {
                info!("hooks: flash churn erases the sector at {:#x}", found);
            }
            found
        }
        known => known,
    };
    if at == NO_SECTOR {
        CHURN_ERRORS.fetch_add(1, Relaxed);
        return;
    }
    match flash.erase(at, at + SECTOR).await {
        Ok(()) => CHURN_ERASES.fetch_add(1, Relaxed),
        Err(_) => CHURN_ERRORS.fetch_add(1, Relaxed),
    };
}

/// The last sector of the `spiffs` data partition, from the partition table. The verdict is
/// `nvs_map::find_scratch_sector` (L1-tested): a table that is malformed, outside the flash or
/// overlapping another partition gives `None` and nothing is erased (safety review of 5.2, F1).
async fn scratch_sector(flash: &mut crate::flash::ParkedFlash) -> Option<u32> {
    // Heap, not stack: the table is 3 KB, and a failed allocation only means no churn.
    let mut table = Vec::new();
    table.try_reserve_exact(PARTITION_TABLE_LEN).ok()?;
    table.resize(PARTITION_TABLE_LEN, 0u8);
    flash.read(PARTITION_TABLE_OFFSET, &mut table).await.ok()?;
    let flash_size = u32::try_from(flash.capacity()).ok()?;
    find_scratch_sector(&table, flash_size)
}

// --- routes ------------------------------------------------------------------------------------------

/// A hook route's answer: the reply (body in the caller's buffer) and its content type.
pub struct Served {
    pub reply: Reply,
    pub content_type: &'static str,
}

pub fn is_hook_path(path: &[u8]) -> bool {
    path.starts_with(b"/debug/")
}

/// Bench images (classic ESP32, not the emulator's) need a live installer session (design D13): the
/// bearer token goes through `InstallerAuth::authorize` with `Access::SESSION`, so no open page
/// reaches a hook. It fails closed: unclaimed unit or lost credentials 409, no or expired token 401,
/// manager not yet installed 503. Sessions come from the login route (task 5.6). esp32s3 L2 images
/// and the esp32 `emu` image (never on hardware) have no gate, except an image built with
/// `force-hook-gate`, which L2 uses to check the gate (`tests/l2/test_auth.py`).
fn installer_gate(authorization: Option<&[u8]>) -> Result<(), ApiError> {
    if !cfg!(any(
        feature = "force-hook-gate",
        all(feature = "esp32", not(feature = "emu-poll-rx"))
    )) {
        return Ok(());
    }
    let now_ms = Instant::now().as_millis();
    INSTALLER_AUTH
        .lock(|a| {
            a.borrow_mut().as_mut().map(|auth| {
                auth.authorize(api::auth::Access::SESSION, authorization, now_ms)
                    .map(|_| ())
            })
        })
        .unwrap_or(Err(ApiError::Busy))
}

/// Fixed-size sink for `write!` into the caller's buffer.
struct Out<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl fmt::Write for Out<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len.checked_add(s.len()).ok_or(fmt::Error)?;
        self.buf
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn json(
    status: u16,
    buf: &mut [u8],
    f: impl FnOnce(&mut Out) -> fmt::Result,
) -> Result<Served, ApiError> {
    let mut out = Out { buf, len: 0 };
    f(&mut out).map_err(|_| ApiError::Busy)?;
    Ok(Served {
        reply: Reply {
            status,
            len: out.len,
            retry_after_s: None,
        },
        content_type: "application/json",
    })
}

/// Decimal digits and nothing else; `u32::MAX` on overflow (so a range check refuses it).
fn digits(text: &[u8]) -> Option<u32> {
    if text.is_empty() || !text.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(core::str::from_utf8(text).ok()?.parse().unwrap_or(u32::MAX))
}

/// What follows `"name":` in a small JSON body.
fn value<'a>(body: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let mut key = heapless::String::<24>::new();
    write!(key, "\"{name}\"").ok()?;
    let at = body.windows(key.len()).position(|w| w == key.as_bytes())? + key.len();
    let rest = body.get(at..)?.trim_ascii_start().strip_prefix(b":")?;
    Some(rest.trim_ascii_start())
}

/// `"name": "<text>"`, without escapes.
fn text<'a>(body: &'a [u8], name: &str) -> Option<&'a str> {
    let rest = value(body, name)?.strip_prefix(b"\"")?;
    let end = rest.iter().position(|b| *b == b'"')?;
    core::str::from_utf8(rest.get(..end)?).ok()
}

/// `"name": <digits>` in a small JSON body; `None` when absent or not a plain number.
fn number(body: &[u8], name: &str) -> Option<u32> {
    let rest = value(body, name)?;
    let len = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    digits(rest.get(..len)?)
}

/// A required number in `min..=max`: 400 when absent, 422 when out of range.
fn required(body: &[u8], name: &'static str, min: u32, max: u32) -> Result<u32, ApiError> {
    let v = number(body, name).ok_or(ApiError::InvalidBody)?;
    if (min..=max).contains(&v) {
        Ok(v)
    } else {
        Err(ApiError::InvalidField {
            field: name,
            min: Some(min),
            max: Some(max),
        })
    }
}

fn contains(body: &[u8], needle: &[u8]) -> bool {
    body.windows(needle.len()).any(|w| w == needle)
}

/// `"badge":"<hex>"` of the body; `None` when absent or `null`.
#[cfg(not(rfid_driver))]
fn badge_number(body: &[u8]) -> Result<Option<BadgeNumber>, ApiError> {
    const KEY: &[u8] = b"\"badge\"";
    let Some(at) = body.windows(KEY.len()).position(|w| w == KEY) else {
        return Ok(None);
    };
    let value = body
        .get(at + KEY.len()..)
        .unwrap_or_default()
        .trim_ascii_start()
        .strip_prefix(b":")
        .ok_or(ApiError::InvalidBody)?
        .trim_ascii_start();
    if value.starts_with(b"null") {
        return Ok(None);
    }
    let hex = value
        .strip_prefix(b"\"")
        .and_then(|rest| rest.split(|&b| b == b'"').next())
        .filter(|hex| hex.len() % 2 == 0 && hex.iter().all(u8::is_ascii_hexdigit))
        .ok_or(ApiError::InvalidBody)?;
    let mut number = [0; MAX_NUMBER_BYTES];
    let bytes = number
        .get_mut(..hex.len() / 2)
        .ok_or(ApiError::InvalidBody)?;
    for (byte, pair) in bytes.iter_mut().zip(hex.as_chunks::<2>().0) {
        *byte = core::str::from_utf8(pair)
            .ok()
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            .ok_or(ApiError::InvalidBody)?;
    }
    BadgeNumber::new(bytes)
        .map(Some)
        .ok_or(ApiError::InvalidBody)
}

/// Answer `method path` (the guard has passed). `buf` is the reply buffer (`STATE_BUF` bytes when
/// the heap allowed, else the small error one: a document that does not fit is 503 `busy`).
pub fn serve(
    ws_clients: usize,
    method: &[u8],
    path: &[u8],
    query: &[u8],
    authorization: Option<&[u8]>,
    body: &[u8],
    buf: &mut [u8],
) -> Result<Served, ApiError> {
    let post = match path {
        b"/debug/stall"
        | b"/debug/hang"
        | b"/debug/panic"
        | b"/debug/deadline"
        | b"/debug/flash-churn"
        | b"/debug/config-delay"
        | b"/debug/history-hold"
        | b"/debug/ota-reset"
        | b"/debug/ota-hold"
        | b"/debug/ota-flip"
        | b"/debug/ota-fail"
        | b"/debug/flash-hold"
        | b"/debug/cache-lines"
        | b"/debug/heap-leave"
        | b"/debug/heap-refuse"
        | b"/debug/join-restart-delay"
        | b"/debug/network-lost"
        | b"/debug/ap-window"
        | b"/debug/mqtt"
        | b"/debug/update-site"
        | b"/debug/stats-reset" => true,
        #[cfg(not(rfid_driver))]
        b"/debug/rfid" => true,
        #[cfg(not(button_driver))]
        b"/debug/button" => true,
        b"/debug/stats" | b"/debug/log" | b"/debug/rng" | b"/debug/noise" => false,
        _ => return Err(ApiError::NotFound),
    };
    if method
        != if post {
            b"POST".as_slice()
        } else {
            b"GET".as_slice()
        }
    {
        return Err(ApiError::MethodNotAllowed);
    }
    if body.len() > MAX_BODY {
        return Err(ApiError::BodyTooLarge);
    }
    installer_gate(authorization)?;
    match path {
        b"/debug/stall" => {
            let ms = required(body, "ms", 0, STALL_MAX_MS)?;
            STALL_MS.store(ms, Relaxed);
            CORE1_WAKE.signal(());
            info!("hooks: control stall of {} ms requested", ms);
            json(200, buf, |o| write!(o, "{{\"stall_ms\":{ms}}}"))
        }
        b"/debug/hang" => {
            HANG.store(true, Relaxed);
            CORE1_WAKE.signal(());
            warn!("hooks: control hang requested");
            json(200, buf, |o| o.write_str("{\"hang\":true}"))
        }
        b"/debug/panic" => {
            if contains(body, b"\"control\"") {
                PANIC_CONTROL.store(true, Relaxed);
                CORE1_WAKE.signal(());
                warn!("hooks: panic on the control turn requested");
                json(200, buf, |o| o.write_str("{\"panic\":\"control\"}"))
            } else {
                warn!("hooks: panic in the HTTP task requested");
                panic!("test hook: panic in the HTTP task");
            }
        }
        b"/debug/deadline" => {
            let mode = if contains(body, b"\"fixed\"") {
                DEADLINE_AT_MS.store(now_ms(), Relaxed);
                DEADLINE_FIXED
            } else if contains(body, b"\"moving\"") {
                DEADLINE_MOVING
            } else if contains(body, b"\"off\"") {
                DEADLINE_OFF
            } else {
                return Err(ApiError::InvalidBody);
            };
            DEADLINE_MODE.store(mode, Relaxed);
            CORE1_WAKE.signal(());
            info!("hooks: injected link deadline mode {}", mode);
            json(200, buf, |o| write!(o, "{{\"deadline_mode\":{mode}}}"))
        }
        b"/debug/flash-churn" => {
            let period = required(body, "period_ms", 0, CHURN_MAX_MS)?;
            if period != 0 && period < CHURN_MIN_MS {
                return Err(ApiError::InvalidField {
                    field: "period_ms",
                    min: Some(CHURN_MIN_MS),
                    max: Some(CHURN_MAX_MS),
                });
            }
            CHURN_NEXT_MS.store(now_ms(), Relaxed);
            CHURN_PERIOD_MS.store(period, Relaxed);
            // The `config` task is waiting on its own deadline; wake it to see this one.
            crate::config_task::CONFIG_WAKE.signal(());
            info!("hooks: flash churn period {} ms", period);
            json(200, buf, |o| write!(o, "{{\"period_ms\":{period}}}"))
        }
        b"/debug/config-delay" => {
            let ms = required(body, "ms", 0, CONFIG_DELAY_MAX_MS)?;
            CONFIG_DELAY_MS.store(ms, Relaxed);
            info!("hooks: config snapshot delay {} ms", ms);
            json(200, buf, |o| write!(o, "{{\"config_delay_ms\":{ms}}}"))
        }
        b"/debug/history-hold" => {
            let ms = required(body, "ms", 0, HISTORY_HOLD_MAX_MS)?;
            HISTORY_HOLD_MS.store(ms, Relaxed);
            info!("hooks: history step hold {ms} ms");
            json(200, buf, |o| write!(o, "{{\"history_hold_ms\":{ms}}}"))
        }
        b"/debug/ota-reset" => {
            let calls = required(body, "calls", 0, 100_000)?;
            OTA_CALLS.store(0, Relaxed);
            OTA_RESET_AFTER.store(calls, Relaxed);
            info!("hooks: reset after {calls} OTA calls");
            json(200, buf, |o| write!(o, "{{\"ota_reset_after\":{calls}}}"))
        }
        b"/debug/ota-hold" => {
            let ms = required(body, "ms", 0, CONFIG_DELAY_MAX_MS)?;
            OTA_HOLD_MS.store(ms, Relaxed);
            info!("hooks: switch hold {ms} ms");
            json(200, buf, |o| write!(o, "{{\"ota_hold_ms\":{ms}}}"))
        }
        b"/debug/ota-flip" => {
            let armed = required(body, "armed", 0, 1)? == 1;
            OTA_FLIP.store(armed, Relaxed);
            info!("hooks: OTA read-back flip armed {armed}");
            json(200, buf, |o| write!(o, "{{\"ota_flip_armed\":{armed}}}"))
        }
        b"/debug/ota-fail" => {
            if !contains(body, b"\"fail\"") {
                return Err(ApiError::InvalidBody);
            }
            let mask = OTA_FAIL_CLASSES
                .iter()
                .enumerate()
                // No class name is part of another, so a plain search finds each.
                .filter(|(_, c)| contains(body, c.as_bytes()))
                .fold(0u8, |m, (i, _)| m | 1 << i);
            OTA_FAIL.store(mask, Relaxed);
            info!("hooks: OTA calls to fail once: mask {mask:#04x}");
            json(200, buf, |o| write!(o, "{{\"ota_fail_mask\":{mask}}}"))
        }
        b"/debug/flash-hold" => {
            let mode = if contains(body, b"\"ipc\"") {
                crate::flash::HOLD_IPC
            } else if contains(body, b"\"rtc\"") {
                crate::flash::HOLD_RTC
            } else if contains(body, b"\"unheld\"") {
                crate::flash::HOLD_READS_UNHELD
            } else {
                return Err(ApiError::InvalidBody);
            };
            crate::flash::set_hold_mode(mode);
            warn!("hooks: flash hold mode {}", mode);
            json(200, buf, |o| write!(o, "{{\"hold_mode\":{mode}}}"))
        }
        b"/debug/cache-lines" => {
            let lines = required(body, "lines", 0, u32::from(u8::MAX))?;
            let lines = u8::try_from(lines).unwrap_or(u8::MAX);
            CACHE_LINES_CAP.store(lines, Relaxed);
            warn!("hooks: read cache capped at {} lines", lines);
            json(200, buf, |o| write!(o, "{{\"lines\":{lines}}}"))
        }
        b"/debug/heap-leave" => {
            let leave = required(body, "bytes", 0, HEAP_LEAVE_MAX)?;
            if leave != 0 && leave < HEAP_LEAVE_MIN {
                return Err(ApiError::InvalidField {
                    field: "bytes",
                    min: Some(HEAP_LEAVE_MIN),
                    max: Some(HEAP_LEAVE_MAX),
                });
            }
            let ms = match number(body, "ms") {
                Some(_) => required(body, "ms", HEAP_LEAVE_MS_MIN, HEAP_LEAVE_MS_MAX)?,
                None => 0,
            };
            let (held, free) = heap_leave(leave as usize);
            let until = if ms == 0 || held == 0 {
                0
            } else {
                now_ms().saturating_add(ms)
            };
            EATEN_UNTIL_MS.store(until, Relaxed);
            warn!("hooks: heap held {} B, {} B free", held, free);
            json(200, buf, |o| {
                write!(o, "{{\"held\":{held},\"free\":{free}}}")
            })
        }
        b"/debug/heap-refuse" => {
            let nth = required(body, "nth", 0, 64)?;
            REFUSED_NTH.store(nth, Relaxed);
            json(200, buf, |o| write!(o, "{{\"nth\":{nth}}}"))
        }
        b"/debug/join-restart-delay" => {
            let s = required(
                body,
                "s",
                JOIN_RESTART_DELAY_MIN_S,
                JOIN_RESTART_DELAY_MAX_S,
            )?;
            JOIN_RESTART_DELAY_S.store(s, Relaxed);
            info!("hooks: setup restart delay {} s for the next joins", s);
            json(200, buf, |o| write!(o, "{{\"join_restart_delay_s\":{s}}}"))
        }
        b"/debug/network-lost" => {
            let s = required(body, "s", 0, NETWORK_LOST_MAX_S)?;
            NETWORK_LOST_S.store(s, Relaxed);
            info!("hooks: the network is out of range for {s} s");
            json(200, buf, |o| write!(o, "{{\"network_lost_s\":{s}}}"))
        }
        #[cfg(not(button_driver))]
        b"/debug/button" => {
            let ms = required(body, "hold_ms", 0, BUTTON_HOLD_MAX_MS)?;
            BUTTON_UNTIL_MS.store(now_ms().saturating_add(ms), Relaxed);
            info!("hooks: button held for {ms} ms");
            json(200, buf, |o| write!(o, "{{\"hold_ms\":{ms}}}"))
        }
        b"/debug/ap-window" => {
            let s = required(body, "s", AP_WINDOW_MIN_S, AP_WINDOW_MAX_S)?;
            AP_WINDOW_S.store(s, Relaxed);
            info!("hooks: access from the board lasts {s} s");
            json(200, buf, |o| write!(o, "{{\"ap_window_s\":{s}}}"))
        }
        b"/debug/mqtt" => {
            let delay = required(body, "ack_delay_ms", 0, 2000)?;
            let trace = required(body, "trace", 0, 1)? == 1;
            crate::mqtt::ACK_DELAY_MS.store(delay, Relaxed);
            crate::mqtt::TRACE.store(trace, Relaxed);
            info!("hooks: MQTT publish delay {delay} ms, trace {trace}");
            json(200, buf, |o| {
                write!(o, "{{\"ack_delay_ms\":{delay},\"trace\":{trace}}}")
            })
        }
        b"/debug/update-site" => {
            let peer = peer(body)?;
            let number = required(body, "authority", 1, TLS_ROOTS.len() as u32)?;
            let anchor = tls_root(number).ok_or(ApiError::InvalidBody)?;
            // A few bytes for each request of a test, for the `'static` of the release's authorities.
            let authorities = Box::leak(Box::new([anchor]));
            UPDATE_SITE.lock(|site| site.set(Some((peer, &*authorities))));
            info!("hooks: updates come from {peer}");
            json(200, buf, |o| write!(o, "{{\"authority\":{number}}}"))
        }
        #[cfg(not(rfid_driver))]
        b"/debug/rfid" => {
            use crate::rfid::sim::State;
            let state = if contains(body, b"\"failed\"") {
                State::Failed
            } else if contains(body, b"\"stalled\"") {
                State::Stalled
            } else if contains(body, b"\"ok\"") || !contains(body, b"\"reader\"") {
                State::Ok
            } else {
                return Err(ApiError::InvalidBody);
            };
            let badge = badge_number(body)?;
            crate::rfid::sim::set(state, badge);
            let present = badge.is_some();
            info!("hooks: reader {state:?}, badge present: {present}");
            json(200, buf, |o| write!(o, "{{\"badge\":{present}}}"))
        }
        b"/debug/stats-reset" => {
            reset_figures();
            info!("hooks: worst-case figures reset");
            json(200, buf, |o| o.write_str("{\"reset\":true}"))
        }
        b"/debug/stats" => json(200, buf, |o| stats(o, ws_clients)),
        b"/debug/log" => log_ring(query, buf),
        b"/debug/noise" => noise(query),
        _ => rng(query, buf),
    }
}

/// `POST /debug/tls` (`m6-tls-client` D11): it waits, so `http.rs` calls it, not [`serve`].
pub const TLS_PATH: &[u8] = b"/debug/tls";
/// The certificates of the test authorities, numbers 1 and 2: public, their keys are test fixtures.
static TLS_ROOTS: [CertificateDer<'static>; 2] = [
    CertificateDer::from_slice(include_bytes!(
        "../../../tests/l2/fixtures/tls/root-rsa.der"
    )),
    CertificateDer::from_slice(include_bytes!(
        "../../../tests/l2/fixtures/tls/root-p384.der"
    )),
];

fn tls_root(number: u32) -> Option<TrustAnchor<'static>> {
    tls_client::authority(TLS_ROOTS.get(number.checked_sub(1)? as usize)?)
}

/// Where the image of an update comes from, and the authority of its certificate.
type UpdateSite = (IpEndpoint, &'static [TrustAnchor<'static>]);
static UPDATE_SITE: Mutex<CS, Cell<Option<UpdateSite>>> = Mutex::new(Cell::new(None));

/// The site given to `/debug/update-site`, instead of the release's.
pub fn update_site() -> Option<UpdateSite> {
    UPDATE_SITE.lock(Cell::get)
}

/// The `address` and the `port` of a request.
fn peer(body: &[u8]) -> Result<IpEndpoint, ApiError> {
    let address: Ipv4Addr = text(body, "address")
        .and_then(|a| a.parse().ok())
        .ok_or(ApiError::InvalidBody)?;
    let port = required(body, "port", 1, u32::from(u16::MAX))?;
    let port = u16::try_from(port).map_err(|_| ApiError::InvalidBody)?;
    Ok(IpEndpoint::new(address.into(), port))
}
const TLS_BYTES_MAX: u32 = 65_536;
const TLS_HOST_MAX: usize = 64;
const TLS_CONNECT: Duration = Duration::from_secs(10);
/// As the upload waits for the MQTT session's memory (`m2-mqtt-client` D5 step 3).
const TLS_MQTT_WAIT: Duration = crate::http::upload::YIELD_WAIT;
const TLS_MQTT_POLL: Duration = Duration::from_millis(20);
/// The whole of a connection, however slowly the server goes.
const TLS_TALK_MAX: Duration = Duration::from_secs(60);
/// More than the longest answer. Under low heap the reply buffer is the small one (`ERROR_BUF`): the
/// request is then refused at once, not after the connection.
const TLS_ANSWER_MAX: usize = 512;

/// The last handshake of `tls.rs`, for `/debug/tls`: the size of its box, the heap free while it was
/// held, the signatures of certificates it computed (0 after a timeout).
static TLS_BOX_BYTES: AtomicU32 = AtomicU32::new(0);
static TLS_HEAP_LOW: AtomicU32 = AtomicU32::new(0);
static TLS_SIGNATURES: AtomicU8 = AtomicU8::new(0);

/// The box of a handshake was just taken.
pub fn note_handshake(box_bytes: usize) {
    if box_bytes > 0 {
        info!("hooks: handshake begins");
    }
    TLS_BOX_BYTES.store(box_bytes as u32, Relaxed);
    TLS_HEAP_LOW.store(crate::heap::free() as u32, Relaxed);
    TLS_SIGNATURES.store(0, Relaxed);
}

/// The handshake ended, as it succeeded or failed; not when it was out of time.
pub fn note_signatures(count: u8) {
    info!("hooks: handshake over, {count} signatures");
    TLS_SIGNATURES.store(count, Relaxed);
}

/// What the answer tells beside the error.
#[derive(Default)]
struct TlsRun {
    signatures: u8,
    connect_ms: u64,
    handshake_ms: u64,
    exchange_ms: u64,
    sent: usize,
    received: usize,
    box_bytes: u32,
    heap_before: usize,
    heap_low: u32,
    heap_after: usize,
    /// What a second [`tls::Memory::take`] said while the connection was open.
    second: Option<&'static str>,
}

/// The error's name and its reason.
type TlsFailure = (&'static str, &'static str);

struct TlsRequest<'a> {
    peer: IpEndpoint,
    host: &'a str,
    authority: u32,
    send: usize,
    read: usize,
}

pub async fn tls(
    stack: Stack<'static>,
    method: &[u8],
    authorization: Option<&[u8]>,
    body: &[u8],
    buf: &mut [u8],
) -> Result<Served, ApiError> {
    if method != b"POST" {
        return Err(ApiError::MethodNotAllowed);
    }
    if body.len() > MAX_BODY {
        return Err(ApiError::BodyTooLarge);
    }
    installer_gate(authorization)?;
    if buf.len() < TLS_ANSWER_MAX {
        return Err(ApiError::Busy);
    }
    let request = TlsRequest {
        peer: peer(body)?,
        // It goes to the log.
        host: text(body, "host")
            .filter(|h| h.len() <= TLS_HOST_MAX && h.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or(ApiError::InvalidBody)?,
        authority: required(body, "authority", 0, TLS_ROOTS.len() as u32)?,
        send: required(body, "send", 0, TLS_BYTES_MAX)? as usize,
        read: required(body, "read", 0, TLS_BYTES_MAX)? as usize,
    };
    let mut run = TlsRun::default();
    let failure = tls_run(stack, &request, &mut run).await.err();
    let (stack_used, stack_size) = crate::stack::high_water();
    json(200, buf, |o| {
        match failure {
            None => o.write_str("{\"error\":null,\"reason\":null")?,
            Some((error, reason)) => {
                write!(o, "{{\"error\":\"{error}\",\"reason\":\"{reason}\"")?;
            }
        }
        let TlsRun {
            signatures,
            connect_ms,
            handshake_ms,
            exchange_ms,
            sent,
            received,
            box_bytes,
            heap_before,
            heap_low,
            heap_after,
            second,
        } = run;
        write!(
            o,
            ",\"signatures\":{signatures},\"connect_ms\":{connect_ms},\"handshake_ms\":{handshake_ms},\
             \"exchange_ms\":{exchange_ms},\"sent\":{sent},\"received\":{received},\"box\":{box_bytes},\
             \"heap_before\":{heap_before},\"heap_low\":{heap_low},\"heap_after\":{heap_after},\
             \"stack\":{stack_used},\"stack_size\":{stack_size},\"second\":"
        )?;
        match second {
            None => o.write_str("null}"),
            Some(second) => write!(o, "\"{second}\"}}"),
        }
    })
}

fn tls_failure(error: tls::Error) -> TlsFailure {
    (error.name(), error.reason())
}

/// MQTT gives its memory and its socket up first, as for an update: a 13th socket would reset the
/// unit (A28). It comes back when the token is dropped, after everything is freed.
async fn tls_run(
    stack: Stack<'static>,
    request: &TlsRequest<'_>,
    run: &mut TlsRun,
) -> Result<(), TlsFailure> {
    let busy = || tls_failure(tls::Error::Busy);
    // An update, or another of these requests, holds the token.
    let _resume = mqtt::request_yield().ok_or_else(busy)?;
    let deadline = Instant::now() + TLS_MQTT_WAIT;
    while mqtt::held_bytes() != 0 {
        if Instant::now() >= deadline {
            return Err(busy());
        }
        Timer::after(TLS_MQTT_POLL).await;
    }
    run.heap_before = crate::heap::free();
    // Out of time, the call is dropped and frees all of it, without a RST.
    let talked = with_timeout(TLS_TALK_MAX, tls_talk(stack, request, run))
        .await
        .unwrap_or(Err(("timeout", "the request took too long")));
    run.heap_after = crate::heap::free();
    talked
}

/// The memory, the socket, then the connection; each exit ends them in the reverse order.
async fn tls_talk(
    stack: Stack<'static>,
    request: &TlsRequest<'_>,
    run: &mut TlsRun,
) -> Result<(), TlsFailure> {
    let authority;
    let trust = Trust {
        authorities: match request.authority {
            0 => &LETS_ENCRYPT,
            number => {
                let invalid = ("invalid_authority", "not a certificate of an authority");
                authority = [tls_root(number).ok_or(invalid)?];
                &authority
            }
        },
        certificate: None,
    };
    let mut memory = tls::Memory::take().map_err(tls_failure)?;
    let (tcp, records) = memory.split();
    let mut socket = TcpSocket::new(stack, tcp.rx, tcp.tx);
    let started = Instant::now();
    let connected = with_timeout(TLS_CONNECT, socket.connect(request.peer)).await;
    run.connect_ms = started.elapsed().as_millis();
    let talked = if matches!(connected, Ok(Ok(()))) {
        let mut connection = tls::connection(&mut socket, records);
        // Or a box that is refused would show the figures of an earlier one.
        note_handshake(0);
        let started = Instant::now();
        let opened = connection.handshake(request.host, trust).await;
        run.handshake_ms = started.elapsed().as_millis();
        run.signatures = TLS_SIGNATURES.load(Relaxed);
        run.box_bytes = TLS_BOX_BYTES.load(Relaxed);
        run.heap_low = TLS_HEAP_LOW.load(Relaxed);
        match opened {
            Ok(()) => {
                // The route holds MQTT's token: no other request reaches this refusal.
                run.second = Some(tls::Memory::take().err().map_or("taken", tls::Error::name));
                let started = Instant::now();
                let exchanged = tls_exchange(&mut connection.tls, request, run).await;
                run.exchange_ms = started.elapsed().as_millis();
                exchanged
            }
            Err(error) => Err(tls_failure(error)),
        }
    } else {
        Err(("tcp", "no connection"))
    };
    tls::reset(socket).await;
    talked
}

async fn tls_exchange(
    connection: &mut TlsConnection<'_, tls::Paced<'_, '_>>,
    request: &TlsRequest<'_>,
    run: &mut TlsRun,
) -> Result<(), TlsFailure> {
    let late = |_| ("timeout", "the server does not follow");
    let lost = |error: TlsError| ("exchange", tls::Error::from(error).reason());
    let mut chunk = [b'x'; 256];
    while run.sent < request.send {
        let len = chunk.len().min(request.send - run.sent);
        run.sent += with_timeout(tls::WRITE_MAX, connection.write(&chunk[..len]))
            .await
            .map_err(late)?
            .map_err(lost)?;
    }
    with_timeout(tls::WRITE_MAX, connection.flush())
        .await
        .map_err(late)?
        .map_err(lost)?;
    while run.received < request.read {
        run.received += with_timeout(tls::READ_MAX, connection.read(&mut chunk))
            .await
            .map_err(late)?
            .map_err(lost)?;
    }
    Ok(())
}

/// Room kept in front of the text of a `/debug/log` answer for `{"boot":"<8 hex>","next":..,
/// "dropped":..,"restarted":false,"text":"` (at most 84 B); the closing `"}` takes 2 more.
const LOG_PREFIX: usize = 96;

/// `GET /debug/log[?after=<next>]`: whole lines of the console ring, read in pieces of 256 B (one
/// critical section each, as the console source of the stream will), as many as the reply buffer
/// holds. Cursor rules and the escaping are `api::console`'s; this is the same read as
/// `render_message`, into the hook's reply buffer (`STATE_BUF`, under that function's `FRAME_BUF`).
fn log_ring(query: &[u8], buf: &mut [u8]) -> Result<Served, ApiError> {
    let after = if query.is_empty() {
        None
    } else {
        Some(
            query
                .strip_prefix(b"after=")
                .and_then(digits)
                .ok_or(ApiError::InvalidBody)?,
        )
    };
    // Room for the escaped text. One whole line is at most `CONSOLE_LINE_MAX` stored bytes, twice
    // that escaped; a buffer that cannot hold one (the small error buffer) is 503, never an empty
    // answer that a reader would retry for ever.
    let room = buf
        .len()
        .checked_sub(LOG_PREFIX + 2)
        .filter(|room| *room >= 2 * CONSOLE_LINE_MAX)
        .ok_or(ApiError::Busy)?;
    let Start {
        pos: start,
        mut dropped,
        restarted,
    } = crate::logger::with_ring(|ring| ring.resolve(after, true));
    let mut pos = start;
    let (mut committed_pos, mut out, mut committed_out) = (start, 0, 0);
    let mut piece = [0u8; PIECE];
    'read: loop {
        match crate::logger::with_ring(|ring| ring.copy_from(pos, &mut piece)) {
            Piece::Overtaken { tail } => {
                if committed_out > 0 {
                    break; // what is whole is sent; the next read reports the gap
                }
                dropped = dropped.saturating_add(tail.wrapping_sub(committed_pos));
                (pos, committed_pos, out) = (tail, tail, 0);
            }
            Piece::Copied(0) => break,
            Piece::Copied(n) => {
                for &b in piece.get(..n).unwrap_or_default() {
                    // The ring holds printable ASCII and `\n`; only `"`, `\` and `\n` need escapes.
                    let escaped: &[u8] = match b {
                        b'"' => b"\\\"",
                        b'\\' => b"\\\\",
                        b'\n' => b"\\n",
                        0x20..=0x7E => core::slice::from_ref(&b),
                        _ => b"?",
                    };
                    if out + escaped.len() > room {
                        break 'read;
                    }
                    buf.get_mut(LOG_PREFIX + out..LOG_PREFIX + out + escaped.len())
                        .ok_or(ApiError::Busy)?
                        .copy_from_slice(escaped);
                    out += escaped.len();
                    pos = pos.wrapping_add(1);
                    if b == b'\n' {
                        (committed_out, committed_pos) = (out, pos);
                    }
                }
                if n < PIECE {
                    break;
                }
            }
        }
    }
    let mut prefix = [0u8; LOG_PREFIX];
    let mut head = Out {
        buf: &mut prefix,
        len: 0,
    };
    write!(
        head,
        "{{\"boot\":\"{:08x}\",\"next\":{committed_pos},\"dropped\":{dropped},\"restarted\":{restarted},\
         \"text\":\"",
        crate::console_path::boot_id()
    )
    .map_err(|_| ApiError::Busy)?;
    let head_len = head.len;
    let end = LOG_PREFIX + committed_out;
    buf.get_mut(end..end + 2)
        .ok_or(ApiError::Busy)?
        .copy_from_slice(b"\"}");
    buf.get_mut(LOG_PREFIX - head_len..LOG_PREFIX)
        .ok_or(ApiError::Busy)?
        .copy_from_slice(prefix.get(..head_len).unwrap_or_default());
    buf.copy_within(LOG_PREFIX - head_len..end + 2, 0);
    Ok(Served {
        reply: Reply {
            status: 200,
            len: head_len + committed_out + 2,
            retry_after_s: None,
        },
        content_type: "application/json",
    })
}

/// Releases the heap of a `/debug/heap-leave` with `ms` once that has passed (`heap::heap_task`).
pub fn release_due_heap() {
    let until = EATEN_UNTIL_MS.load(Relaxed);
    if until != 0 && now_ms() >= until {
        EATEN_UNTIL_MS.store(0, Relaxed);
        let (_, free) = heap_leave(0);
        warn!("hooks: heap released, {} B free", free);
    }
}

/// Releases the heap `/debug/heap-leave` held, then (`leave` > 0) takes pieces until at most
/// `leave` plus one piece is free. Returns the bytes held and free. Reads the allocator directly,
/// so `heap.min_free` stays the low-water mark of the firmware's own use.
fn heap_leave(leave: usize) -> (usize, usize) {
    drop(EATEN.lock(|eaten| core::mem::take(&mut *eaten.borrow_mut())));
    let mut pieces = Vec::new();
    if leave > 0 && pieces.try_reserve_exact(EATEN_MAX_PIECES).is_ok() {
        while pieces.len() < EATEN_MAX_PIECES
            && esp_alloc::HEAP.free() > leave.saturating_add(EATEN_PIECE)
        {
            let mut piece = Vec::new();
            if piece.try_reserve_exact(EATEN_PIECE).is_err() {
                break;
            }
            piece.resize(EATEN_PIECE, 0);
            pieces.push(piece);
        }
    }
    let held = pieces.len() * EATEN_PIECE;
    EATEN.lock(|eaten| *eaten.borrow_mut() = pieces);
    (held, esp_alloc::HEAP.free())
}

fn reset_figures() {
    for figure in [
        &control_stats::WORST_SLOTS_RUN_US,
        &control_stats::WORST_APPLIER_RUN_US,
        &control_stats::WORST_RAPI_GAP_MS,
        &RAPI_RTT_WORST_MS,
        &SNAPSHOT_AGE_WORST_MS,
        &FLASH_WORST_US,
        &FLASH_OPS_WITHOUT_TURN,
        &FLASH_TURN_WAIT_WORST_US,
        &FLASH_READ_WORST_US,
        &FLASH_HOLDS_RETRIED,
        &FLASH_HOLD_TIMEOUTS,
        &FLASH_HOLD_ANSWER_WORST_US,
        &CORE0_LAG_WORST_US,
        &CORE0_WAIT_WORST_US,
        &CORE0_WAIT_WORST_AT_MS,
        &CORE0_WAIT_WORST_RUN_US,
        &CORE0_WAIT_WORST_RAN_US,
        &STUCK_TURNS,
        &ZERO_WAIT_CAPS,
        &COMMANDS_WOKEN,
        &COMMANDS_AT_DEADLINE,
    ] {
        figure.store(0, Relaxed);
    }
    CACHE_HEAP_FREE_WORST.store(u32::MAX, Relaxed);
    CORE0_WAIT_WORST_THREAD.store(u32::MAX, Relaxed);
    STORE_WORST.lock(|worst| worst.set(StoreTiming::default()));
    for hist in [&SUBMIT_TO_ANSWER, &APPLY_TO_WAKE, &SIGNAL_TO_WAKE] {
        hist.reset();
    }
}

fn stats(o: &mut Out, ws_clients: usize) -> fmt::Result {
    let worst = STORE_WORST.lock(Cell::get);
    let (main_used, main_total) = crate::stack::high_water();
    let free = crate::heap::free();
    write!(
        o,
        "{{\"uptime_ms\":{},\"rapi\":{{\"gap_worst_ms\":{},\"round_trip_worst_ms\":{}}},\
         \"control\":{{\"turns\":{},\"slots_run_worst_us\":{},\"applier_run_worst_us\":{},\
         \"stuck_turns\":{},\"zero_wait_caps\":{},\"deadline_mode\":{}}},\
         \"snapshot_age_worst_ms\":{},\"stack\":{{\"main_used\":{main_used},\"main_total\":{main_total}",
        Instant::now().as_millis(),
        control_stats::WORST_RAPI_GAP_MS.load(Relaxed),
        RAPI_RTT_WORST_MS.load(Relaxed),
        CORE1_ALIVE.load(Relaxed),
        control_stats::WORST_SLOTS_RUN_US.load(Relaxed),
        control_stats::WORST_APPLIER_RUN_US.load(Relaxed),
        STUCK_TURNS.load(Relaxed),
        ZERO_WAIT_CAPS.load(Relaxed),
        DEADLINE_MODE.load(Relaxed),
        SNAPSHOT_AGE_WORST_MS.load(Relaxed),
    )?;
    if let Some((used, total)) = crate::stack::control_high_water() {
        write!(o, ",\"control_used\":{used},\"control_total\":{total}")?;
    }
    write!(
        o,
        "}},\"commands\":{{\"woken\":{},\"at_deadline\":{},\"submit_to_answer_us\":",
        COMMANDS_WOKEN.load(Relaxed),
        COMMANDS_AT_DEADLINE.load(Relaxed)
    )?;
    SUBMIT_TO_ANSWER.write(o)?;
    o.write_str(",\"apply_to_wake_us\":")?;
    APPLY_TO_WAKE.write(o)?;
    o.write_str(",\"signal_to_wake_us\":")?;
    SIGNAL_TO_WAKE.write(o)?;
    write!(
        o,
        "}},\"heap\":{{\"free\":{free},\"min_free\":{},\"used\":{}}},\
         \"flash\":{{\"worst_op_us\":{},\"churn_erases\":{},\"churn_errors\":{},\"ops\":{},\
         \"ops_without_turn\":{},\"turn_wait_worst_us\":{},\"reads\":{},\"read_worst_us\":{},\
         \"hold_mode\":{},\"holds\":{},\"holds_retried\":{},\"hold_timeouts\":{},\
         \"hold_answer_worst_us\":{},\"hold_answer_sum_us\":{},\"core0_lag_worst_us\":{},\"core0_wait_worst_us\":{},\"cache_heap_free_worst\":{},\"cache_lines_cap\":{},\"cache_hot_reserve\":{},\
         \"store_worst\":{{\"total_us\":{},\"flash_op_us\":{},\"paced_wait_us\":{},\"yield_us\":{},\
         \"cache_read_us\":{},\"preempted_us\":{},\"hold_retry_us\":{},\"hold_retries\":{},\"other_us\":{},\"logical_reads\":{},\"flash_reads\":{},\"stretch_worst_us\":{}}}}},\
         \"ws\":{{\"clients\":{ws_clients}}},\
         \"hooks\":{{\"stall_pending_ms\":{},\"hang\":{},\"config_delay_ms\":{},\"config_observations\":{},\"churn_period_ms\":{}}}",
        crate::heap::min_free(),
        esp_alloc::HEAP.used(),
        FLASH_WORST_US.load(Relaxed),
        CHURN_ERASES.load(Relaxed),
        CHURN_ERRORS.load(Relaxed),
        FLASH_OPS.load(Relaxed),
        FLASH_OPS_WITHOUT_TURN.load(Relaxed),
        FLASH_TURN_WAIT_WORST_US.load(Relaxed),
        FLASH_READS.load(Relaxed),
        FLASH_READ_WORST_US.load(Relaxed),
        crate::flash::hold_mode(),
        FLASH_HOLDS.load(Relaxed),
        FLASH_HOLDS_RETRIED.load(Relaxed),
        FLASH_HOLD_TIMEOUTS.load(Relaxed),
        FLASH_HOLD_ANSWER_WORST_US.load(Relaxed),
        FLASH_HOLD_ANSWER_SUM_US.load(Relaxed),
        CORE0_LAG_WORST_US.load(Relaxed),
        CORE0_WAIT_WORST_US.load(Relaxed),
        CACHE_HEAP_FREE_WORST.load(Relaxed),
        CACHE_LINES_CAP.load(Relaxed),
        crate::storage::CACHE_HOT_RESERVE,
        worst.total_us,
        worst.flash_op_us,
        worst.paced_wait_us,
        worst.yield_us,
        worst.cache_read_us,
        worst.preempted_us,
        worst.hold_retry_us,
        worst.hold_retries,
        worst.other_us,
        worst.logical_reads,
        worst.flash_reads,
        worst.stretch_worst_us,
        STALL_MS.load(Relaxed),
        HANG.load(Relaxed),
        CONFIG_DELAY_MS.load(Relaxed),
        CONFIG_OBSERVATIONS.load(Relaxed),
        CHURN_PERIOD_MS.load(Relaxed),
    )?;
    write!(
        o,
        ",\"captive\":{{\"http\":{},\"dns\":{}}},\"join\":{{\"stage_worst_us\":{}}},\
         \"ap\":{{\"held\":{},\"total\":{}}}",
        CAPTIVE_HTTP.load(Relaxed),
        CAPTIVE_DNS.load(Relaxed),
        JOIN_STAGE_WORST_US.load(Relaxed),
        crate::ap_service::HELD_BYTES.load(Relaxed),
        crate::ap_service::TOTAL_BYTES.load(Relaxed),
    )?;
    o.write_str(",\"core0_wait\":")?;
    write_core0_wait(o)?;
    o.write_str("}")
}

/// `bytes=N` from the query: the answer's length, its body generated as it is written.
fn noise(query: &[u8]) -> Result<Served, ApiError> {
    let wanted = query
        .strip_prefix(b"bytes=")
        .and_then(digits)
        .ok_or(ApiError::InvalidBody)?;
    if !(1..=NOISE_MAX_BYTES).contains(&wanted) {
        return Err(ApiError::InvalidField {
            field: "bytes",
            min: Some(1),
            max: Some(NOISE_MAX_BYTES),
        });
    }
    Ok(Served {
        reply: Reply {
            status: 200,
            len: usize::try_from(wanted).map_err(|_| ApiError::Busy)?,
            retry_after_s: None,
        },
        content_type: NOISE_CONTENT_TYPE,
    })
}

/// The next piece of the `/debug/noise` body with `left` bytes to go, and what is left after it:
/// byte `i` of the body is `NOISE[i % 1024]`, written a table at a time through `write_all`, the
/// path of an asset body (`assets::Payload`). A table in flash, not a buffer: the writing future
/// sits in the connection tasks' statics, which must not grow (design D14).
pub fn noise_chunk(left: usize) -> (&'static [u8], usize) {
    let n = left.min(NOISE.len());
    (NOISE.get(..n).unwrap_or_default(), left - n)
}

/// xorshift32 from 0x2545f491, the low byte of each step (the L2 test regenerates it).
static NOISE: [u8; 1024] = {
    let mut table = [0u8; 1024];
    let mut x: u32 = 0x2545_f491;
    let mut i = 0;
    while i < table.len() {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        table[i] = x as u8;
        i += 1;
    }
    table
};

/// `bytes=N` from the query, drawn through the same `rng::fill` as every secret (refused before the
/// radio has started: 503).
fn rng(query: &[u8], buf: &mut [u8]) -> Result<Served, ApiError> {
    let wanted = query
        .strip_prefix(b"bytes=")
        .and_then(digits)
        .ok_or(ApiError::InvalidBody)?;
    if !(1..=RNG_MAX_BYTES).contains(&wanted) {
        return Err(ApiError::InvalidField {
            field: "bytes",
            min: Some(1),
            max: Some(RNG_MAX_BYTES),
        });
    }
    let len = usize::try_from(wanted).map_err(|_| ApiError::Busy)?;
    let out = buf.get_mut(..len).ok_or(ApiError::Busy)?;
    crate::rng::fill(crate::rng::Purpose::DebugRng, out).map_err(|_| ApiError::Busy)?;
    Ok(Served {
        reply: Reply {
            status: 200,
            len,
            retry_after_s: None,
        },
        content_type: "application/octet-stream",
    })
}
