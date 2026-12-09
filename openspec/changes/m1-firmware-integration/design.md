# Design

## Context

- See proposal.md (Why). The crates this change drives, and how they expect to be driven:
  - `rapi::link` / `evse-core::charger::Charger` (charge-control D13): feed `handle_bytes`, `handle_tick`, `command`, `set_wall_clock`, `set_installer_max`; after every input drain `poll_transmit(now)` and write each frame at once, then drain `poll_event`; sleep until `next_deadline_ms()` (which may already be due). `Charger` is about 3 KB: keep it in a static.
  - `config::ConfigManager` (m1-config D1, D6, D8): `load` at boot, `observe_settings`, `stage_*`, `poll_write` → `Step::Run(Op)` performed by the firmware and reported with `done`, or `Step::Report(Completion)`; `factory_reset`, `reset_complete`, `is_resetting`. `config::clock::SntpClient` is the sans-IO SNTP schedule and reply check (m1-config D9).
  - `api` (m1-api-v1 D1, D3, D7, D11): `guard`/`route`/`render`, `queue::Slots` (one static, shared by both cores), `installer::Applier` (doorbell path), `installer_auth::InstallerAuth` (PIN steps of 1000 iterations, ≈ 50 ms each at L2-indicative cost), `reset::ResetFlow`, `ws::Hub`/`Client`, `state::Snapshot`/`state_doc`.
- Glue obligations to honour, verbatim in `m1-api-v1/tasks.md` "Workflow follow-up" (7 lines, l.79–85: command path, factory reset, installer applier, PIN writes, event stream, HTTP time bounds, picoserve binding with DHCP option 15 and the provisioning AP) and `m1-config/tasks.md` (flash backend, SNTP, RNG nonce, `BUILD_UNIX_S`); `m1-rapi-link-and-constraints` and `m1-charge-control` follow-ups (glue loop, watchdog, L2 scenarios 1, 4–7). D3–D6 below map each one to a mechanism; groups 3, 5 and 6 verify them.
- Runtime: esp-hal 1.2.3 + esp-rtos 0.4 (Embassy) + esp-radio 1.0.0-beta.1, pinned in `spikes/fw-nostd/Cargo.toml`, Xtensa toolchain in `spikes/TOOLCHAIN.md`. Provisional until the bench (m0-foundations 6.2). The spike proved at L2 (esp32s3): STA, AP fallback, HTTP/WS, mDNS, dual core with RAPI on core 1 (`rapi_core=1`). On the classic ESP32, esp-emu 1.5.0 completes no interrupt-driven async UART I/O in either direction (RAPI RX and console TX; `rx_fifo_full_threshold = 1` does not help). With two emulator-only spike features, `emu-poll-rx` (poll the RX FIFO with `read_buffered` + `yield_now`) and `emu-console-uart0` (blocking console on UART0/GPIO1, RAPI moved to UART1 GPIO17/18), the spike's esp32 smoke passes at L2 (commits 801180a, 5db75f5; `spikes/fw-nostd/README.md`). Oddity: on the emulated classic chip a task waiting only on an Embassy timer is never woken (Embassy `Instant::now()` does advance, ~200 RX polls per ms, measured; the emulator log just shows 0 until the first RX line), so a lost first RAPI frame never timed out (CI run 48231011018) and timing results on esp32 L2 are unreliable. The `emu` image therefore polls `Instant::now()` for its reply timeout and poll pause, and the L2 harness holds the chip in reset until the relay is attached to esp-emu's UART1 TCP bridge. fw-nostd on classic ESP32 silicon remains unproven (L3).
- Board fact (spike `board.rs` l.3–8, README): on `openevse_wifi_v1` the RAPI link uses GPIO1/GPIO3, the UART0 pins that the USB-serial bridge also sees; Nova's console is UART2 TX on GPIO16, which needs a serial adapter on the board. So on the real board **nothing Nova prints is visible over USB**.
- Facts read from crate source for this design (evidence: local registry copies of the pinned versions):
  - esp-storage 0.10.0 defaults to `MultiCoreStrategy::Error` on multi-core chips: a write or erase while the other core runs fails with `OtherCoreRunning` (`src/common.rs` l.115–123, 277–288). With `multicore_auto_park()`, `with()` parks the other core (`pre_write`), runs the ROM call under esp-storage's own per-instance `esp_sync::RawMutex` (interrupts off on the calling core only, for the ROM call only), then unparks (`post_write`) (`src/common.rs` l.253–258, 292–303, 339–349; `src/lib.rs` l.66–76). Between park and lock, and between unlock and unpark, the calling core's interrupts are on. Reads are never parked (`internal_read`, l.149–158), whereas ESP-IDF disables the caches for every SPI1 operation, reads included. A write from an unaligned buffer goes through a 4 KiB stack buffer (`src/nor_flash.rs` l.175). `FlashStorage::new` panics if called twice (l.112–114). The park and the `Error` check are compiled only with esp-hal's `unstable` feature (`if_unstable_hal!`, l.281, 293): without it both strategies silently do nothing. Consequence: the spike's OTA writer (`FlashStorage::new`, default strategy) most likely fails since the dual-core layout of task 4.7; its OTA L2 pass predates 4.7 (unverified, not needed here).
  - picoserve 0.21.0 has `Timeouts { start_read_request, persistent_start_read_request, read_request, write }` (`src/lib.rs` l.116–136) applied to request reads and response writes (l.326–329, 400, 492; `src/io.rs` l.262–274, 331, 366). Whether `write` also bounds WebSocket frames after the upgrade is unverified (task 5.8 checks; otherwise the glue wraps each send in a timeout).
  - esp-radio 1.0.0-beta.1: "The radio blobs require optimization level 2 or 3 to function correctly" (`src/lib.rs` l.94–103). The spike builds release with `opt-level = "s"` for everything, so esp-radio was below the documented level.
  - embassy-net 0.9.1 has the feature `dhcpv4-hostname` (option 12, `src/lib.rs` l.154–156); option 15 needs the patch described in m1-api-v1 D9.
  - esp-rtos 0.4.0: the thread-mode executor's pender resumes the owner thread through the shared scheduler (`src/embassy/mod.rs` l.69–120, 148–162), so a waker fired on core 1 can resume a core-0 task. Wake latency across cores is unverified (task 5.4 measures).
  - `api::queue`: once the erase is accepted, the latch is held until the restart (`crates/api/src/queue.rs` l.25–27), so `Slots::is_latched()` covers `ConfigManager::is_resetting()` for every core-1 check.

## Goals / Non-Goals

**Goals:** run the domain crates unchanged on the target; meet every glue obligation with a named mechanism; keep control timing independent of the network; make the remaining L2 tasks runnable; give the owner a USB provisioning path that works on the real board; state the budgets that keep TLS, OCPP 1.6J, OTA and the UI possible later.

**Non-Goals:** the UI, Wi-Fi scan, MQTT/HA, OTA upload, TLS, LCD (see proposal); a host-testable glue crate (D1); diagnostics endpoints in release images; import of upstream settings (QB); the final runtime decision.

## Decisions

### D1. Promote the spike into `firmware/esp32`; freeze the spike
- New crate `firmware/esp32`, its own Cargo workspace (like the spikes) so `cargo test --workspace` never needs Xtensa; the host workspace adds `firmware` to `exclude`. `crates/rapi/tests/unsafe_policy.rs` already scans crates outside the workspace that depend on `rapi`/`api` for `InstallerGrant`; task 1.1 checks it finds `firmware/esp32`.
- Started by copying from `spikes/fw-nostd`:

| Spike module | Fate |
|---|---|
| `board.rs`, `logger.rs` (async console drain), `stack.rs` (stack painting), `heap.rs` | kept; the log ring and its HTTP route only with `test-hooks` (D13) |
| `main.rs` dual-core start, `custom_halt` → `software_reset` | kept, restructured (D2) |
| `net.rs`, `ap_dhcp.rs`, `mdns.rs` | kept, adapted (D10, D11) |
| `wifi.rs` | rewritten: stored credentials, WPA2 AP, no build-time secrets (D10) |
| `rapi_link.rs` | UART rx pattern kept; the read-only poller is replaced by the `Charger` (D4) |
| `http.rs` | rewritten as the picoserve binding of `api` (D12) |
| `emu-poll-rx`, `emu-console-uart0` (5db75f5) | kept as emulator-only features of the esp32 build, allowed only in the separate `emu` image kind (D13), never flashed on hardware; the emu console is our own ROM `uart_tx_one_char` writer (`console.rs`, `$` → `~`) because esp-println is `no-op` on esp32 (D9) |
| `mqtt.rs`, `tls.rs`, `ota.rs`, `pin_bench.rs`, `/status`, WS echo | dropped; they stay in the spike for reference (MQTT M3, TLS M6, OTA its own change) |

- The spike is frozen (no new features) until m0-foundations 6.2 records the runtime decision. Its no-TLS build was fixed by 801180a (task 1.4, done).
- Rejected: growing the spike in place (bench hacks, build-time credentials and unauthenticated OTA in the same crate as production code). Rejected: rewriting from scratch (loses the proven pin map, dual-core start and radio setup).
- Rejected: a host-testable `crates/glue` holding the control turn. `crates/api/tests/end_to_end.rs` (m1-api-v1 7.1) already models the glue sequence on the host; what remains risky (cross-core wakes, locks, flash stalls, timing) only shows at L2/L3. The control turn (D4) is written against domain types only, so it can move into a crate later if an ESP-IDF fallback needs it.

### D2. Task and core layout
| Core | Task | Owns | Wakes on |
|---|---|---|---|
| 1 | `control` | `Charger` (static), UART TX | RX bytes, `next_deadline_ms`, publish timer (500 ms), `CORE1_WAKE` |
| 1 | `uart_rx` | UART RX → same-core `Pipe<NoopRawMutex, 256>` | UART interrupt |
| 0 | `config` | `FlashStorage` (sole owner, behind `ParkedFlash`, D7), `ConfigManager` (behind a core-0 lock) | `poll_write`/deadline, `SNAPSHOT_TO_CONFIG`, staged jobs, `CONFIG_WAKE` (it re-checks the predicate `SLOTS.erase_ordered()` on every wake) |
| 0 | `installer_submit` | nothing; drives `Applier::poll_submit` | verdict change, `SUBMIT_WAKE` (after every `Applier::run`, including one that drops a stale doorbell), `RESUBMIT_MS` timer while `apply_pending()` |
| 0 | `events` | `ws::Hub` (`StaticCell`, core-0 only) | `EVENTS` channel |
| 0 | `http` × 7 (station) + × 2 (AP) | one TCP socket each; a WS session holds its task | accept |
| 0 | `wifi` | `WifiController` (sole owner) | connect/disconnect, AP client join/leave, AP fallback timer |
| 0 | `net_sta`, `net_ap`, `dhcp_watch`, `ap_dhcp`, `mdns`, `sntp` | stacks, `HostPolicy` data, UDP sockets | network |
| 0 | `supervisor` | watchdog, image confirm, restart | 1 s tick, `RESTART` |
| 0 | `log_drain` | console UART | log queue |

- Core 1 runs nothing else, ever. Everything that can block for more than a few ms (PIN steps ≈ 50 ms, flash ops, TCP, radio) is on core 0. esp-rtos preempts the core-0 executor thread for the radio threads, so a 50 ms PIN step delays other core-0 tasks, not Wi-Fi (scheduler behaviour from source, not measured).
- Boot order: init, heap, logger → read the partition table → classify `nvs` and, if blank or upstream, format it (D8) → read all records and build `ConfigManager::load(records, device_id)` → build `Charger::new(charger_config(), boot_settings())` and `Applier::new(accepted_installer_max_ma())` from that one state (obligation: never one without the other) → start core 1 with the `Charger` (UART created on core 1, as in the spike) → start the radio → TRNG usable (D13) → stacks, services. The first-boot format and the boot reads run before core 1 starts, so they need no parking.

### D3. Cross-core primitives and lock rules
| Static | Type | Direction | Full / overflow |
|---|---|---|---|
| `SLOTS` | `api::queue::Slots` (its own critical sections) | both | no free slot → 503 `busy` |
| `CMD` | `Channel<CS, QueuedCommand, 4>` | 0 → 1 | `try_send` fails → drop the `Pending` (frees the slot) → `Outcome::QueueFull` → 503 `busy` |
| `REPLY_WAKE` | `[Signal<CS, ()>; SLOTS]` | 1 → 0 | latest wins |
| `APPLIER` | `blocking_mutex::Mutex<CS, RefCell<Applier>>` | both | n/a |
| `DOORBELL` | `Channel<CS, Doorbell, 1>` | 0 → 1 | full → drop (one already waits; `poll_submit` re-rings after `RESUBMIT_MS`) |
| `WALL_CLOCK` | `Signal<CS, (mono_ms, unix_s)>` | 0 → 1 | latest wins |
| `CORE1_WAKE` | `Signal<CS, ()>` | 0 → 1 | raised after any push to `CMD`, `DOORBELL`, `WALL_CLOCK`, and by `ParkedFlash` (D7) |
| `SNAPSHOT` | `blocking_mutex::Mutex<CS, Cell<Option<Snapshot>>>` | 1 → 0 | overwritten |
| `SNAPSHOT_TO_CONFIG` | `Signal<CS, ()>` | 1 → 0 | latest wins |
| `PUBLISH_REQ` | `AtomicBool` + `CORE1_WAKE` | 0 → 1 | the restart path asks for a publish now (D5); core 1 clears it with `swap(false)` |
| `CONFIG_OBSERVED_AT` | `AtomicU32` (ms) | 0 → 0 | `read_at_ms` of the last snapshot the `config` task took; the restart wait reads it (D5) |
| `SUBMIT_WAKE` | `Signal<CS, ()>` | 1 → 0 | latest wins |
| `EVENTS` | `Channel<CS, Event, 16>` | 1 → 0 | `try_send` fails → event dropped; clients see a `seq` gap answered by a state ≤ 1000 ms (api `ws` module doc) |
| `CORE1_ALIVE` | `AtomicU32` | 1 → supervisor, `ParkedFlash` | counter, bumped at the end of a turn |
| `CONTROL_STATS` (`test-hooks`) | atomics | 1 → 0 | worst time inside `Slots::run` / `Applier::run`, worst RAPI gap and round trip |

`CS` = `CriticalSectionRawMutex` (esp-hal multi-core critical section: interrupts off plus a cross-core spinlock). Rules:
- Only the rows above cross cores (core-0-only signals such as `CONFIG_WAKE` are not listed). Core-0-only state (`ConfigManager`, `InstallerAuth`, `HostPolicy` data) lives in `Mutex<NoopRawMutex, RefCell<_>>` statics on core 0; `Hub` is `RefCell`-based and `!Sync` (`ws.rs` l.15), so it lives in a `StaticCell` handed to the core-0 tasks by reference.
- No blocking lock and no `RefCell` borrow is held across an `.await`. The installer PUT lock is the one lock held across awaits, by design (stage → verdict), so it is an async `embassy_sync::mutex::Mutex<NoopRawMutex, ()>`. Nothing awaits inside `Slots::run` or `Applier::run` (obligation).
- Lock order: PUT lock → config → applier. `Applier::run` is never called from a `Slots::run` closure and `Slots` is never called from an apply closure (nested borrow panics, obligation).
- Critical sections stay short: a `Snapshot` copy, a slot update, a channel push. UART writes and rendering happen outside them. The one long critical section is a flash operation on core 0 (D7), during which core 1 is parked.

### D4. The control turn on core 1 (safety path)
One loop, in this order, each turn:
1. Take the inputs that arrived.
2. Feed them. Immediately before `handle_bytes`, set `charger.hold_local_resume(SLOTS.is_latched())` (new `evse-core` method, task 3.2; the latch covers the erase phase, Context), then `handle_bytes(now, rx)` from the pipe; the latest `WALL_CLOCK` as `set_wall_clock(now, unix_s + now.saturating_sub(mono_ms)/1000)`; `handle_tick(now)`.
3. For each `QueuedCommand` in `CMD`: `SLOTS.run(&q, now, |c| charger.command(now, c))` (timed into `CONTROL_STATS`). After the batch: drain `poll_transmit`, **publish the snapshot and signal `SNAPSHOT_TO_CONFIG` first, then signal `REPLY_WAKE` for each run command**, so no client sees an answer before the configuration task can see the state it produced (D5 restart).
4. If a `Doorbell` is in `DOORBELL`: lock `APPLIER`, `run(doorbell, &SLOTS, |s| apply_to_charger(&mut charger, now, s))`, unlock, signal `SUBMIT_WAKE` (applied or dropped).
5. After every input of steps 2–4 (not once at the end): drain `poll_transmit(now)`, writing each frame to the UART at once (≤ 40 B, ≈ 3.5 ms at 115200 baud), outside any lock.
6. Drain `poll_event` into `EVENTS` with `try_send`.
7. If `PUBLISH_REQ.swap(false)` (read and cleared in one atomic step, so a request raised during the publish is not lost) or 500 ms since the last publish: `SNAPSHOT = Snapshot::read(&charger, now)`, signal `SNAPSHOT_TO_CONFIG`.
8. `CORE1_ALIVE += 1` (the end of a completed turn, which is what D7 and D9 rely on).
9. `test-hooks` only: stall or hang on request (D13).
10. Wait for the first of: pipe readable, `next_deadline_ms()`, publish deadline, `CORE1_WAKE`. A deadline already due loops at once.

Failure behaviour: a stalled turn publishes nothing (API shows `unknown` within 2500 ms), applies no queued command after its deadline (504 never applied), sends no heartbeat pulse once the target is older than its 10 s TTL (link D7: controller at 6 A ≤ 40 s), and the supervisor restarts Nova after 10 s without progress (D9). RX bytes lost while core 1 is parked or slow become checksum/timeout failures that the link retries.

**Remaining button window (accepted by safety review 0.2):** the latch is read once per `handle_bytes` call. If core 0 takes the latch while core 1 is inside that call, a button press in the same bytes can still resume: at most one `$FE` (still subject to the 60 s minimum off time, charge-control D11), followed by the reset's own mode Off → `$FS`. One extra relay cycle at most, no current above any cap. `hold_local_resume(true)` also cancels a button resume that was decided but whose `$FE` has not been sent yet (task 3.2 tests the race at L1, 5.7 injects `$AN 0` at L2). An unowned button (`ButtonNotOwned`) resumes inside the controller, outside Nova; the reset's Off then pauses it again. Closing the window fully would need the latch read inside `Charger`, i.e. `evse-core` depending on `api`; rejected. **Undo rule** (task 3.2, safety re-pass 3): the undo of a button resume is kept while the press's effect lasts (a controller reboot or a closing gate no longer drops it); it is spent by a wake frame taken, an API resume or Off→Normal, a new user pause, or an active state read after the press. Accepted residual: a press followed by a controller self-wake (delay timer) before the latch is not undone, so the user pause is not restored; the controller closed the relay by itself, and the reset's Off follows within a turn (inside the bound above).

### D5. Core-0 request paths
- **Commands** (obligation "command path"): `route` → `SLOTS.submit(cmd, now)`; `None` → 503 `busy`. `CMD.try_send(queued)`; failure → drop the `Pending` → 503. Else raise `CORE1_WAKE`, then loop: `select(REPLY_WAKE[slot].wait(), Timer::at(deadline))` → if `pending.is_done()` or the deadline passed → `finish()` and render only its `Outcome`. The handler never adds its own 504 on an outer timeout; dropping the `Pending` (client gone) frees the slot. Fallback if the cross-core wake proves unreliable at L2: also poll `is_done()` every 20 ms (task 5.4 decides).
- **GET state / info**: copy `SNAPSHOT`, build `StateContext` (clock status and `jump_count() > 0` from the `sntp` task's mirror, `pin_status`, `commissioned`, `warnings` from config), render with `state_doc(&snapshot, now, &ctx)` at serve time; `test-hooks` records the worst snapshot age at serve time.
- **Installer PUT limits** (obligation "installer applier"): take the async PUT lock, then config lock → `APPLIER.stage(...)` (→ `ConfigManager::stage_installer`), release config and applier, wait for the verdict (the `config` task delivers every completion, in order, to `Applier::completed`; no timeout, every job ends with one completion), release the PUT lock, then wait ≤ `APPLY_TIMEOUT_MS` polling `poll_put(ticket)`. `installer_submit` task: under `APPLIER`, `poll_submit(now)` → if a `Doorbell`, release the lock, `DOORBELL.try_send`, raise `CORE1_WAKE`; sleep until the next verdict or `RESUBMIT_MS` while `apply_pending()`. Separate depth-1 channel, never the user-command channel.
- **PIN** (obligation "PIN writes"): login and PIN-check handlers call `step_*`/`poll_pin(now, 1000)` and `yield_now()` between steps. Every `PinPoll::Stage` goes to `ConfigManager::stage_credentials` under the config lock, its result back through `InstallerAuth::staged` (lock contention → `Err(StageError::Busy)`), and the `config` task delivers credentials completions to `InstallerAuth::completed`. No `Stage` is ever dropped on the floor: a dropped one locks login until restart (429).
- **System PUT**: `installer::stage_system`, verdict through `system_result`, applied at restart.
- **Factory reset** (obligation "factory reset"): the handler polls `ResetFlow::step` at least on every new snapshot (it waits on a per-handler 250 ms timer, below the 500 ms publish period); on `Send` → `CMD.try_send`, else `queue_full()`; on `Accepted(order)` it returns a reply that owns `order` (D12) and is dropped after the 202 is written or when the write times out. Dropping that reply raises `CONFIG_WAKE`; the `config` task checks the predicate `SLOTS.erase_ordered()` on every wake and calls `factory_reset(now)` (no other path), and once `reset_complete()` requests `RESTART`. Sources outside `Slots` in M1: only the front button (held by step 2 of D4; the installer PUTs and `Applier::run` refuse by themselves).
- **Restart** (`reset::restart` token, or a completed reset; safety review 0.2): on `RESTART` the `supervisor` notes `t_req`, sets `PUBLISH_REQ` and raises `CORE1_WAKE`, then waits, within 2000 ms in total, until (1) the `config` task has taken a snapshot with `read_at_ms ≥ t_req` from `SNAPSHOT_TO_CONFIG` and passed it to `observe_settings` (a firmware-side record, `CONFIG_OBSERVED_AT`, an atomic the config task sets on every snapshot it takes, whether or not `observe_settings` returns early, as it does once a factory reset completed; a mark inside m1-config would make every reset restart wait the full 2000 ms), (2) no config `Op` is in flight (a whole map store or erase, garbage collection included, not one `NorFlash` call, so a restart never lands mid-GC), and (3) no user write is due (new `ConfigManager` accessor, task 2.7); then `software_reset()`. Reason: a mode Off is stored within ≈ 1 s (m1-config D6); restarting before the config task has even seen it would bring back a stored Normal that resumes after the dwell. Together with D4 step 3 (publish before answering), an Off that was answered 200 is always observed before the accessor is consulted. Limit-only changes in their 30 s coalescing window are not waited for (bounded by every cap, as on a power cut). If writes keep failing, the restart still happens at 2000 ms, as a power cut would (`settings_not_saved` was shown).

### D6. Event stream (obligation "event stream")
- `events` task: `EVENTS.receive()` → `hub.push_event(e)` (the only fan-out) → signal every WS connection task.
- A WS connection task: `hub.admit()` in the upgrade handler (503 `too_many_clients` before the upgrade), holds the `Client` for its life (every exit drops it), loops on `select(500 ms timer, its wake signal, client frame)` → `client.poll(now, &SNAPSHOT copy, &ctx, buf)` → send. The 500 ms timer is independent of core 1, so a stalled core turns the stream `unknown` within `read_at + 2500 ms`. Client frames > 125 B close with 1009 (`ws::client_frame`).
- `Hub` and the sessions are core-0 only; WS tasks and the `events` task are on the same executor, so `RefCell` is enough.

### D7. Flash ownership and the other core (safety-relevant; safety review 0.2: sound)
One `FlashStorage` exists (it panics on a second `new`), owned by the `config` task behind a small async `NorFlash` wrapper `ParkedFlash` in the firmware; later OTA and image confirmation go through the same owner (D9 asks it to write `otadata`). **An operation is one `NorFlash` write or erase call** made by `sequential-storage` (one map store can issue several: item write, and on garbage collection a sector erase plus migrated items).

For each operation `ParkedFlash`:
1. waits until ≥ 20 ms have passed since the previous operation ended;
2. notes `CORE1_ALIVE`, raises `CORE1_WAKE` and waits ≤ 100 ms for the counter to advance (one completed control turn); if it does not, it proceeds (a hung core 1 is the watchdog's job, D9);
3. copies the data into a static word-aligned 1 KiB buffer, so esp-storage never uses its 4 KiB stack copy (`nor_flash.rs` l.175); a write call larger than the buffer (a record is ≤ 512 B plus the item header, so only migrated data in garbage collection) is split into 1 KiB chunks, each chunk its own park (spacing applies per call, not per chunk);
4. runs the esp-storage call with `multicore_auto_park()` **inside `critical_section::with` on core 0**. Core 0 then holds the global critical section from before the park to after the unpark, so (a) core 1 cannot be parked while it holds that critical section (at worst it is parked spinning for it), and (b) core 0's interrupts stay off from park to unpark, so between park and unpark core 0 runs only esp-storage and the ROM flash routine. Core 1 may still be parked holding other esp-sync spinlocks (esp-rtos scheduler, esp-alloc, the Embassy time queue); that is safe only because nothing on core 0 takes them in that interval. Hence the rule: **inside the `critical_section::with` closure, no logging, no allocation, no channel or `Signal` operation, nothing but the esp-storage call** (anything else risks an ABBA deadlock with a parked core 1).
- esp-hal is built with `unstable`, pinned with a comment in `Cargo.toml`: without it `multicore_auto_park()` and the `Error` check compile to nothing (Context) and flash writes would run with core 1 executing from flash.
- **Read-only mode** (safety review 0.2): when the map reports corruption at boot (the first-boot classifier saying "other" only means not to format: the partition is opened as Nova's map, and a map that does not open reads as corrupted), `ParkedFlash` refuses every write and erase and the `config` task answers every `Op` with `done(ok = false)` (no `provisioning` record is staged either). m1-config D4 would otherwise stage writes (the user Off, an on-device AP password), and a `sequential-storage` store or garbage collection on a corrupted map may erase or migrate sectors, losing installer and credentials records and making the next boot look fresh (claim reopened on a commissioned unit). Only a USB erase leaves this mode.
- **Run-time latch** (safety re-pass 0.2): the same mode is entered at run time on the first `Corrupted` error `sequential-storage` returns from any fetch, store, remove or garbage collection (variant name to confirm against the pinned version, task 2.3), and stays until reboot. A warning is raised (`settings_not_saved` plus a storage-corrupted log line), every later `Op` is answered `done(ok = false)` without touching the flash, and the image is not marked valid if that is still pending (D9). Without it m1-config's retry every `RETRY_MS` would run store and garbage collection again and again on a damaged map, the same claim-reopening risk as at boot. Other errors (flash I/O, full storage) are not latched: the old record is intact and m1-config retries. The latch lives in the map adapter (`store`/`fetch`/`remove` over a generic async `NorFlash`), which is host-buildable and shared with `tools/nova-nvs`, so it is checked at L1 on an in-RAM flash (task 2.3).
- **Answer of task 2.3 (sequential-storage 8.0.2, pinned `=`, read in its source):** the variant is `Error::Corrupted { .. }`. Every public map call auto-repairs on `Corrupted` before returning (erases half-erased pages, erases the partially open page and redoes an interrupted migration): `Corrupted` reaches the caller only when the repair failed, after it wrote. An L1 test shows the crate alone, on a map whose buffer page reads as closed, erasing the newest page and losing the installer record. The adapter (`crates/nvs-map`) therefore (1) runs every read with writes and erases refused by a guard between the map and the flash (a refused write during a read can only be the repair: latch, nothing written), and (2) before `load` and every store audits the two marker words of every page, read-only, for the states that make a store or the repair act on corruption (half-erased page, partially open page followed by a non-open page, two partially open pages, no open page); such a map is latched before anything is written. Consequences: a power cut in the middle of a garbage-collection erase or migration, which the crate would repair, now boots read-only with every record unreadable (USB erase needed), as this D7 rule says; and an item whose data fails the crate's CRC is skipped silently, so a damaged newest record reads as its previous version, or absent, not as unreadable. Residual: corruption the crate finds only in the middle of a store (an item it cannot find again during a migration) is still repaired with writes allowed; a `Corrupted` it returns then latches. Erase is a tombstone (empty value, one item write) rather than `remove_item` (marks old items one by one).

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. `ParkedFlash`: auto-park inside the global critical section, per operation, with spacing and one core-1 turn between operations (chosen)** | ≈ 80 lines in the firmware | core 1 halted at an arbitrary instruction outside any critical section for one operation; core-0 interrupts off for the same time | nothing; OTA reuses it |
| A0. `multicore_auto_park()` alone (first draft) | a few lines | **deadlock**: core 1 parked while holding the global critical section or the scheduler lock, a core-0 ISR between park and lock (or unlock and unpark) spins on it → watchdog reset | — |
| B. Cooperative quiesce: core 1 acknowledges at the top of its turn, then is parked | ≈ 100 lines, a handshake with timeout | a stalled core 1 delays every write until the timeout | nothing |
| C. Control path in IRAM + `multicore_ignore` | IRAM for rapi + evse-core + executor + rodata | not feasible beside the radio blobs on ESP32 (estimate) | — |

B is the fallback if task 7.2 shows a fault. `embassy-embedded-hal`'s blocking adapter is not used: it would put several operations back to back without a yield.

**Reads** are not parked by esp-storage. They happen at boot (before core 1 starts) and at run time inside `sequential-storage` (lookups, garbage collection). By default (safety review 0.2) `ParkedFlash` also parks core 1 around each run-time read call, under the same critical section, without the 20 ms spacing, with read calls split into ≤ 1 KiB chunks so each park lasts well under a millisecond (estimate). Both chips use the same path so L2 exercises it. Relaxing it on the classic ESP32 waits for L3 task 9.4.

Failure behaviour: core 1 is halted for one operation (an erase: tens to a few hundred ms, datasheet class, unmeasured); core 0's interrupts are off for that time too, so Wi-Fi is deaf for it; UART bytes may be lost and are retried by the link. A configuration write spans several operations, each ≥ 20 ms apart plus a core-1 turn, so m1-config D6's "Off stored within 1000 ms" must be re-checked against the worst-case operation count of a store with garbage collection (task 7.2; if it does not hold, the D6 bound is restated with safety review).

### D8. Storage backend, first boot and provisioning
- `sequential-storage` map over the `nvs` partition (located at boot, D2), through `ParkedFlash`. Key = `RecordKey` (1..=5), value = the record envelope of m1-config D2 (≤ 512 B). The m1-config D6 backend contract (atomic replace/erase; `done(ok = false)` only with the old record intact) is met by the map's item semantics (unverified for power cuts: m1-config 6.3, L3). The `config` task is the "≈ 20-line loop" of m1-config D1: `poll_write` → op → `done` → dispatch the completion to `Applier::completed`, `InstallerAuth::completed` or the system PUT waiter, in order.
- First boot rule (spec `config-storage`): format only a blank partition or one whose every non-erased sector has a valid ESP-IDF NVS page header (32-byte header with a CRC32 over bytes 4..28; ESP-IDF NVS docs, https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/storage/nvs_flash.html, layout to confirm in task 2.2). That check is a pure function in `crates/config` (L1, fuzzed). Any other unreadable state boots with every record unreadable (m1-config D4: gate closed, recovery required, no claim) and needs `espflash erase-region`. Rejected: format on any map error — a transient read error or a torn GC would wipe the credentials and reopen the trust-on-first-use claim on a commissioned unit.
- `provisioning` record (key 5, `config` crate): `{ ap_psk }`, a `Secret`, 8..=63 printable ASCII; not erased by `factory_reset` (Q1).
- **`tools/nova-nvs` is the M1 provisioning path** (host, depends on `config` and `sequential-storage`; same map code as the target, so it is also an L1 format check). `nova-nvs provision` generates the AP password from the host OS CSPRNG (12 characters from a 31-symbol alphabet without look-alikes, ≈ 59 bits), optionally adds a `system` record with the home Wi-Fi SSID/passphrase, **prints the password**, and writes an `nvs` partition image that `build.sh --nvs` merges into the flash image or that is flashed at the `nvs` offset of the partition table. That image overwrites the whole partition, so it is for first installs and recovery. L2 uses the same tool (`system` with esp-emu's `myssid`/`mypassword`), since esp-emu cannot join Nova's AP.
- In read-only mode (D7) the AP uses a password drawn into RAM only, printed on the console, never stored.
- On-device generation remains for a blank `nvs` without a `provisioning` record (D10); that password is readable only on the GPIO16 console (Context), so in practice a unit flashed without a provisioning image must be re-flashed with one (QA).

### D9. Supervision
- Hardware watchdog: TIMG1 MWDT (TIMG0 drives esp-rtos), stage 0 action = system reset, timeout 5 s, fed by `supervisor` (a core-0 task, so its own running is core 0's liveness) every 1 s only if `CORE1_ALIVE` advanced within the last 10 s. A hung core 0 stops the feed (reset ≤ 5 s); a hung core 1 stops it after 10 s (reset ≤ 15 s). 10 s > the target TTL, so L2 stall tests see the link's own behaviour first; the `test-hooks` stall is capped at 8 s. A flash operation (≤ a few hundred ms) and a PIN step (≈ 50 ms) are far below both bounds. esp-hal API name to confirm in task 6.1.
- Panic and console (rewritten by task 1.1, from the esp-backtrace 0.20.0 and esp-println 0.18.0 sources). A panic → esp-backtrace → `custom_halt` → `software_reset()` (spike, kept); the reset cause is logged at boot (it cannot tell a panic from a requested restart; an RTC panic marker is a possible later addition). esp-backtrace takes no writer: it prints only through `esp_println::println!` (`src/lib.rs` l.87–92), and esp-println's output is a cargo feature (`auto`, `uart`, `jtag-serial` or `no-op`, one `PrinterImpl` alias) with no hook for a sink of our own; on esp32 `auto` and `uart` call the ROM `uart_tx_one_char`, i.e. UART0, whose pins GPIO1/3 are the controller's RAPI line (a panic before core 1 maps GPIO1 to UART1 would print into the controller's RX). So on esp32, every image kind builds esp-println with `no-op`: a panic prints nothing. esp32s3 keeps `auto` (no controller on its UART0). The log goes out on UART2/GPIO16 through the `logger` drain task. The emulator console is not esp-println but our own ROM writer (`console.rs`, one critical section per record, `$` → `~`), so its filter covers every byte the `emu` image prints, and the `emu` image has no UART driver for the console. Not under our control: the ROM and the second-stage bootloader print on UART0 (GPIO1, the controller's RX) before the app starts, as the upstream firmware's do (ROM banner and `boot:` lines, no `$`, so no RAPI frame); the bootloader is the prebuilt one bundled with espflash, and a quieter one is not worth a custom bootloader build. Inside the app, GPIO1 keeps its IO_MUX default (U0TXD) until core 1 maps it to UART1 with `with_tx`, so core 0 does not start the radio before then: `main` waits (5 ms steps, at most 1 s, then a warning and on it goes) for `rapi_link::UART_READY`, an `AtomicBool` core 1 sets right after the UART is built, so a ROM `ets_printf` from the radio blobs cannot reach the controller's RX. Rejected: driving GPIO1 high as a plain output at the top of `main` (hands the pin over twice and its effect on the IO_MUX default is unverified).
- A restart is never treated as "charging stopped": the link resyncs from the controller (scenario 5), and the 60 s dwell applies only to resumes (charge-control, owner option A).
- Image validity: after 30 s with `CORE1_ALIVE` moving, config loaded **with every record readable or absent on a healthy or freshly formatted map** (not in read-only mode, whether entered at boot or latched at run time before the mark, D7, and no record unreadable: an image that cannot read the configuration should roll back), and the HTTP server listening, `supervisor` asks the flash owner to mark the running slot valid through `esp-bootloader-esp-idf` (the spike's 30 s auto-confirm). Without it, a rollback-capable bootloader would revert an upstream → Nova OTA at the next reboot. This is the only OTA code in M1. Consequence, accepted (availability, not safety): a unit whose stored record is newer than the image understands (a Nova rollback after a format bump) or whose storage has bit rot never marks the image valid, so a rollback-capable bootloader reverts it at the next reboot; the unit charges and is reachable meanwhile, and recovery is a USB flash.

### D10. Wi-Fi and provisioning AP
- `wifi` task, sole owner of `WifiController`. System record has an SSID → station, reconnect backoff 1 → 10 s; after 60 s without a station → AP + station, retries go on; station up → AP off. No SSID (fresh unit, or `system` unreadable: m1-config D4 fail-safe) → AP only, at once.
- **While at least one client is associated to the AP, station retries slow to one per 60 s**: a station scan or connect attempt can move the radio channel and drop the AP client in the middle of setup. Checked on hardware in 9.2.
- AP: SSID = hostname, WPA2-Personal, channel 6 unless the station dictates. Password from the `provisioning` record (normally written by `nova-nvs`, D8). If absent, the task starts the radio in station mode, draws the same 12-character form from the TRNG, stages the record, then starts the AP; if storing it fails, the AP starts with it anyway, a warning is raised, and a new one is drawn at the next boot. A password generated on the device is written to the console UART directly, bypassing `log` (never in the ring). The AP serves the same router, host check and Hub (the AP address joins the allowed IPv4 set; no DHCP domain on the AP).
- First setup without scan: join the AP → `POST /api/v1/auth/pin` (claim) → login → `PUT /api/v1/installer/system` with SSID/PSK → restart. With a `nova-nvs` image that already holds the home Wi-Fi, the AP is not needed at all. Wi-Fi scan is deferred to the Web UI change, which adds the endpoint to `api/openapi.yaml` first; the `wifi` task, as sole owner, then takes a scan request over a channel.

### D11. DHCP, mDNS, SNTP
- Station stack: `dhcpv4-hostname` with the stored hostname (option 12). Option 15: vendored embassy-net 0.9.1 patch in `firmware/patches/embassy-net` via `[patch.crates-io]` (parameter request list 1, 3, 6, 15; keep the raw options of each ACK; an accessor), offered upstream. `dhcp_watch` passes the whole options area of each ACK to `guard::accept_dhcp_domain(hostname, options)` and stores the result in the core-0 `HostPolicy` data; cleared on expiry, loss or disconnect. If the patch slips, ship with `dhcp_domain` null (m1-api-v1 D9 degradation) and say so in the task report.
- mDNS: the spike's edge-mdns responder on the station stack, `<hostname>.local` A record + `_http._tcp` port 80.
- SNTP: `sntp` task drives `SntpClient` (`network_up`/`down`, `query_due`, `start_query(now, nonce)`, `on_reply`), resolves the stored server with embassy-net DNS, one UDP socket. Each accepted sample → `WALL_CLOCK.signal((mono_ms_at_receive, unix_s))` + `CORE1_WAKE`. Status and counters are mirrored for `StateContext`. `BUILD_UNIX_S` comes from `build.rs`: the git commit time (`SOURCE_DATE_EPOCH` if set), never below 1767225600.

### D12. HTTP server
- picoserve 0.21, 7 tasks on the station stack, 2 on the AP stack, one connection each. `Hub` admits ≤ 3 WS clients in total, so ≥ 4 station tasks always serve plain HTTP (spec `http-server`). Timeouts: start 5 s, persistent 1 s, read 5 s (m1-api-v1 D8), write 2 s.
- Every request: build `api::Request` from picoserve parts (bounded copies: path 64, Host 70, Origin 128, Authorization 80, body 1024) → `guard` with the per-request `HostPolicy` view → `route` → handler → `render`. No picoserve type leaks into `api`. The picoserve request buffer is 2048 B (headers + 1024 B body).
- **Held tokens** (obligation "HTTP time bounds"): the reset and restart handlers return a response type that owns the `EraseOrder` (or the `Restart` token). It is dropped after its body is written, or when the write times out or the connection future is dropped, which orders the erase (or lets the restart proceed) on every path.
- Embedded assets: `build.rs` gzips files from `firmware/esp32/ui/` (one placeholder `index.html` now; the UI change drops its bundle there) into a table `path → (bytes, content type, ETag = content hash)`. Every asset is served with the headers of spec `http-server` (`no-cache` + `ETag`), after the Host check. Long `max-age` for hashed asset names and the FS-override option of the plan come with the UI change (YAGNI: no hashed assets yet).
- Station resources: 7 HTTP + DHCP + DNS + SNTP + mDNS = 11 sockets; AP: 2 HTTP + DHCP server = 3. Sized exactly (YAGNI); MQTT (M3) adds one.

### D13. RNG, build profile, features
- RNG: `TrngSource::new(RNG, ADC1)` kept alive for the firmware's life; tokens (`Sessions`), PIN salts, SNTP nonces, an on-device AP password and the embassy-net seeds are drawn from `Trng` only after the radio has started (m1-api-v1 obligation). Quality check is m1-api-v1 8.2 (L3, task 9.8).
- Profile: release `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`; `[profile.*.package.esp-radio] opt-level = 3` (evidence above). Size delta recorded by task 1.3.
- Features: `esp32` (default, hardware), `esp32s3` (L2), `test-hooks` with the routes `POST /debug/stall {ms ≤ 8000}` (5.3, 7.3, 8.4), `POST /debug/hang` (core-1 loop never returns, 6.1), `POST /debug/panic` (6.2), `POST /debug/flash-churn {period_ms}` (erases a scratch sector of the unused FS partition, for m1-config 6.1/6.2), `GET /debug/stats` (worst RAPI gap and round trip, worst time inside `Slots::run` and `Applier::run`, worst snapshot age at serve time, stack high-water per core, heap free/min, longest flash operation), `GET /debug/log` (8 KB ring), `GET /debug/rng?bytes=N` (raw TRNG output, for m1-api-v1 8.2), `POST /debug/config-delay {ms}` (delays the `config` task's snapshot observation, for the D5 restart test). Hook routes go through the API guard (Host, Origin); on esp32 bench images they also need an installer session. Emulator-only features `emu-poll-rx` and `emu-console-uart0` (Context) build the esp32 `emu` image only (below).
- Image kinds (safety re-pass 0.2): `release` (no hooks, hardware), `test` (`test-hooks`; esp32s3 L2 and esp32 bench hardware), `emu` (`build.sh emu esp32`: `test-hooks` + `emu-poll-rx` + `emu-console-uart0`, for esp-emu only). The `emu` kind is separate because `emu-console-uart0` puts the console on UART0, i.e. GPIO1 = controller RX on openevse_wifi_v1, and moves RAPI to GPIO17/18: flashed on a bench unit it would talk to the controller through the log and could not run any bench test. Defence in depth, the `emu` UART0 console writer replaces every `$` with `~` so no log line (the spike logs raw frames with checksums) can parse as a RAPI command.
- Release guard, default-deny (safety review 0.2, re-pass): `build.rs` (1) fails any build with an `emu-*` feature unless `NOVA_IMAGE=emu`, (2) fails `NOVA_IMAGE=test` with any `emu-*` feature, (3) fails `test-hooks` unless `NOVA_IMAGE` is `test` or `emu`, in every profile (a dev-profile image is flashable too: `cargo run` uses the runner of `.cargo/config.toml`), so `NOVA_IMAGE=release` with hooks fails, and (4) fails a `feature=` cfg in the effective rustflags, which would switch a feature on behind Cargo's back. Only `build.sh test` sets `NOVA_IMAGE=test`, only `build.sh emu` sets `NOVA_IMAGE=emu`; the bench tasks (9.x) flash `test` images only. A plain `cargo build --release --features test-hooks` therefore fails, and so does `cargo build --features test-hooks`; `firmware/esp32/check-guard.sh` runs these refusals. The same script `build.sh` makes builds reproducible: `SOURCE_DATE_EPOCH` defaults to the commit time (the app descriptor's build time follows it), the app descriptor carries `NOVA_VERSION`, and `--remap-path-prefix` removes the home, checkout, target and toolchain paths from the image. Accepted gaps: deliberate misuse such as `cargo rustc -- --cfg 'feature="test-hooks"'` (the cfg reaches only the final crate, not `CARGO_ENCODED_RUSTFLAGS`) passes the guard, and the `emu` image does not refuse to run outside esp-emu (no cheap, reliable signal that the code is under the emulator was found; the `$` → `~` filter and the separate image kind are the protection). Rejected: grepping the release ELF for symbols (fragile under LTO). Rejected: hooks always compiled and gated at runtime (one config bit away from a remote stall).

### D14. Budgets (classic ESP32, 4 MB board)
| Item | Budget | Basis |
|---|---|---|
| App image, release, no TLS | ≤ 1,474,560 B gate (spec); target ≤ 1,250,000 B at the end of this change | slot 1,966,080 B; spike esp32 no-TLS 932,192 B (801180a, with MQTT/OTA; 891,216 B at 3d32f02); + domain crates, serde-json-core, sha2/pbkdf2, postcard, sequential-storage, esp-radio at opt 3: estimate +150–300 KB |
| Measured, task 1.3 (skeleton: radio + station + embassy-net + `rapi` link, no domain crates, no HTTP; `firmware/esp32` at d17fe34) | release esp32 | esp-radio at `opt-level = "s"` (the spike's setting): **584,080 B**; at `opt-level = 3`: **589,744 B** (+5,664 B, +1.0 %). Only the radio crate changed between the pair (`--config profile.release.package.esp-radio.opt-level="s"`). Also at opt 3: `test` esp32 589,744 B (hooks add nothing yet), release esp32s3 554,640 B, `test` esp32s3 554,976 B (with the fixture join), `emu` esp32 584,992 B. The skeleton is about 340 KB below the spike because it has none of MQTT, OTA, HTTP, WS echo, mDNS, AP DHCP and the log ring; the headroom estimate above is therefore unchanged until groups 2–5 land |
| Later, same slot | UI ≤ 100 KB gzip (plan), MQTT/HA client (M3) | target leaves ≈ 220 KB |
| TLS (M6) | +≈ 385 KB measured (spike at 801180a: 1,317,456 vs 932,192 B) | will not fit under the gate on 4 MB with M1 + UI + MQTT → TLS/OCPP 16 MB-only unless trimmed (spec §21.6 anticipates it; Q3) |
| Free heap after all M1 services | ≥ 80 KB (D6 bar) | keeps room for one future TLS session (≈ 42 KB measured on S3) |
| Static data (`.data` + `.bss`, from the map file) | recorded per build; must link with the spike's heap regions unchanged (98,768 B reclaimed + 52 KB main, `spikes/fw-nostd/src/heap.rs`), which compete with it for DRAM | the line items below are its main parts |
| Core-1 stack | 8 KB static, high-water ≤ 50 % | spike 6 KB with 2.5 KB peak; `Charger` is static, not on the stack |
| Core-0 main stack | high-water recorded; no 4 KiB flash copy buffer on it (`ParkedFlash` passes aligned buffers, D7) | esp-storage `nor_flash.rs` l.175 |
| HTTP/WS connection tasks | ≤ 48 KB static for the 9 tasks (estimate: 1 KB rx + 1.5 KB tx socket buffers + 2 KB request buffer + future state) | measured in task 7.1 |
| Network stack storage (both stacks' socket sets) | recorded | from the map file |
| Log ring | 8 KB, `test-hooks` images only | |
All RAM figures are L2-indicative on esp32s3 (the esp32 emulated spike reports 152,016 B free heap at boot) and must be re-measured on the classic ESP32 (L3).

### D15. L2 test plan
Image: `esp32s3` + `test-hooks`, merged with an `nvs` image from `tools/nova-nvs`. Chain: esp-emu ↔ `nova-rapi-relay --strict --augment` ↔ OpenEVSE_Emulator (pinned digest). Harness: pytest in `tests/l2/` reusing `test_smoke_chain.py` fixtures; wait on log lines, never fixed sleeps (addendum §7 gotcha).

- esp-emu 1.5.0 can dump flash: `--control-tcp` answers `read-region <offset> <length> <file>` (also `write-region`, `erase-region`; `--save-state`). Checked on a `build.sh test esp32s3 --nvs` image: the 20,480 B read back at 0x9000 equal the image byte for byte. Task 2.6 compares partition bytes through it; no `test-hooks` read-back route is needed.
- On the classic ESP32 esp-emu 1.5.0 never returns from the Wi-Fi controller setup (the log stops after `core1-started`; the frozen `fw-nostd` spike built with `emu-console-uart0,emu-poll-rx` stops at the same point), while the same code on esp32s3 joins `myssid` and gets 10.0.2.2 (task 1.3). The `emu` esp32 image therefore checks only what needs no radio (RAPI link, console filter, boot, nvs bytes); every L2 check that needs the network (groups 4 and 5) runs on the esp32s3 `test` image, and the classic chip's radio is L3. Unknown whether a newer esp-emu fixes it. Only the esp32s3 `test` image joins the fixture access point; esp32 bench `test` images start the radio without credentials (a WPA2 network with public credentials could be hosted by anyone near the bench).

| Item | Test | CI |
|---|---|---|
| Scenario 1 cold boot, boot lock | frame order `$GV $GY ($SY) $SV $GE $GC $GS`, `$SB` only after a target, `/state` link `syncing` until then | PR |
| Scenario 2 plug → charge → unplug | simulator REST plug/unplug; WS states and events; session energy monotonic (no MQTT/UI in M1) | PR |
| Scenario 3 limit down then up | `$SC` for a decrease within one control cycle of the 200 answer (relay timestamps); increase resolved through all caps | PR |
| Scenario 4 controller reboot | relay `reboot`: re-send before `$GV`, resync, no false stop | nightly |
| Scenario 5 Nova reboot | esp-emu `--control-tcp` reset: no `$FS` on restart, resync, records survive (record whether esp-emu keeps flash across reset) | nightly |
| Scenario 6 link cut 10 s / 90 s | relay `cut`: `link: down`, only `$GV` probes, recovery; commands accepted and applied at resync (m1-api-v1 failure modes supersede the addendum's "rejected" wording; follow-up for the coordinator). 6 A fallback observed only if the relay's augment models it, else L3 (link 7.4) | PR |
| Scenario 7 bad frames | relay drop/corrupt/garbage/over-long: retries, no desync, no panic | nightly |
| m1-api-v1 8.3 | `tests/l2/api_guard.sh` | nightly |
| m1-api-v1 8.4 | 5 min pause/resume flood at 10 Hz, count `$FE` | nightly |
| m1-api-v1 8.5 | stall hook, two installer PUTs | nightly |
| Obligation checks | 504 never applied; 4 cancelled requests; WS `unknown` ≤ 2500 ms; reset during charge (with an injected `$AN 0`); reset with a client that stops reading; restart right after Off with the config task delayed | nightly |
| m1-config 6.4 | local SNTP server on the host (gateway 10.0.2.1): good, wrong nonce, stratum 0, LI 3 | nightly |
| m1-config 6.1 / 6.2 | flash-churn hook during polling and command traffic; L2 is indicative (esp-emu does not model cache stalls, to be recorded) | nightly |
| firmware-runtime isolation | HTTP flood + WS during charge, `GET /debug/stats` worst gap, `Slots::run` time, snapshot age | nightly |
| Classic ESP32 (task 8.7) | scenario 1 smoke on the esp32 `emu` image (`emu-poll-rx` + `emu-console-uart0`, D13); functional only, no timing assertions (a task waiting only on an Embassy timer is never woken under esp-emu) | PR |

Stays L3: classic ESP32 boot and every RAM figure, AP join with its password, watchdog on silicon, flash pause times and reads under churn, DHCP option 12/15 against a real router (m1-api-v1 8.6), heartbeat fallback timing, PIN timing (m1-api-v1 8.1), RNG quality (m1-api-v1 8.2), power cuts (m1-config 6.3: run on the release esp32 image provisioned by `nova-nvs` with installer, user and credentials records, writes triggered through the API, power cut by the relay-controlled or bench supply).

### Keeping later work unblocked
- OTA: one flash owner with parking (D7) and the image-confirm path (D9) are what an OTA change needs; the partition tables stay upstream's.
- MQTT/HA (M3): one more core-0 task and socket; commands go through `Slots` and must check the latch (api `reset` doc).
- TLS/OCPP (M6): network-side tasks on core 0; heap budget keeps one session; size is the binding constraint (D14, Q3).
- TFT (M6): a core-0 display task reading `SNAPSHOT`; ILI9488 boards are 16 MB.

## Failure modes
| Failure | Behaviour |
|---|---|
| Core 1 stalls | no publish → API/WS `unknown` ≤ 2500 ms; queued commands 504 and never applied; pulses stop after the 10 s TTL → controller 6 A ≤ 40 s; watchdog restart ≤ 15 s |
| Core 0 stalls (network, flash, bug) | control continues; watchdog restart ≤ 5 s; link resyncs after restart without assuming a stop |
| Panic anywhere | reset, then as above |
| Command channel or slots full | 503 `busy`, nothing applied |
| Events channel full | events dropped, `seq` gap, state within 1000 ms |
| Doorbell dropped | re-rung after `RESUBMIT_MS` while `apply_pending()` |
| Flash write/erase | core 1 parked for one operation, never inside the global critical section; core-0 interrupts off for that operation; RX bytes may be lost → retried frames; ≥ 20 ms and a core-1 turn between operations |
| Core 1 does not advance before a flash operation | the operation proceeds after 100 ms; the watchdog owns a hung core 1 |
| Flash op cannot start or fails | `done(ok = false)` with the old record intact → m1-config retry rules and warnings |
| `sequential-storage` reports corruption at run time | read-only latched until reboot, warning, no more flash writes or erases, m1-config retries answered failed without flash access; image not marked valid if still pending |
| `nvs` missing, or unreadable non-upstream data | all records unreadable: gate closed, recovery required, no claim, no auto-format; storage read-only (no write, no erase), AP password in RAM only; image not marked valid |
| Upstream NVS found | formatted once, fresh unit (gate closed until commissioning); upstream Wi-Fi settings lost (QB) |
| AP password cannot be stored | AP starts with the drawn password, warning, new password at next boot |
| Wi-Fi down | control unaffected; AP after 60 s; SNTP status ages; DHCP domain cleared |
| AP client connected while the station retries | station retries slowed to 60 s so the AP channel stays put |
| Fresh unit | AP only, WPA2 with the per-unit password; no charging until commissioning (m1-config Q1) |
| Slow or hostile HTTP peer | closed by read/write timeouts; ≥ 4 HTTP connections stay for commands; reset `EraseOrder` released on write timeout |
| SNTP spoof or silence | m1-config D9: ignored and counted; clock stays unset or ages |
| Factory reset with a button press | local resume held from the next `handle_bytes`; at most one `$FE` in the D4 window, then the reset's `$FS` |
| Restart requested | publishes, waits ≤ 2000 ms until the config task has observed the fresh snapshot, no config `Op` is in flight and no user write is due, then restarts |

## Risks / Trade-offs
- [fw-nostd has never run on classic ESP32 silicon; under esp-emu it runs only with emulator-only UART workarounds, and timer wake-ups are unreliable there] → esp32 L2 is a functional smoke only (task 8.7), timing stays on esp32s3 L2 and L3; QC proposes a spike go/no-go on the bench now; task 9.1 is an early bench smoke; the ESP-IDF fallback rewrites only `firmware/esp32`.
- [Upstream → Nova OTA switch: formatting upstream NVS loses the home Wi-Fi; the unit comes up AP-only with a password visible only on GPIO16] → in M1, first installs are by USB with a `nova-nvs` provisioning image (QA, QB); importing the upstream SSID/passphrase is the alternative of QB.
- [Parking core 1 at an arbitrary point (D7 A)] → inside the global critical section so no lock can be held by the parked core; measured by task 7.2; option B is ready as a fallback.
- [Flash reads are not parked by esp-storage] → reads under churn in 7.2 (indicative) and 9.4 (classic ESP32); fallback: park around reads.
- [A config store with garbage collection spans several spaced operations; "Off stored within 1000 ms" may not hold] → measured in 7.2; m1-config D6 restated with safety review if needed.
- [Core-0 interrupts off during an erase; Wi-Fi deaf for that time] → erases are rare (≈ 80 writes per sector); L3 measure.
- [Button resume window during a reset (D4)] → at most one `$FE` then `$FS`; accepted by safety review 0.2, tested at L1 (3.2) and L2 (5.7).
- [Cross-core wake latency unknown] → task 5.4 measures; 20 ms `is_done()` polling as fallback.
- [picoserve write timeout may not cover WebSocket frames] → task 5.8 checks; per-send timeout in the glue otherwise.
- [`sequential-storage` power-fail behaviour unverified] → CRC envelope fails safe (m1-config D2); L3 power cuts (m1-config 6.3).
- [The ESP-IDF NVS header check could misjudge an exotic upstream layout] → fails safe (no format; USB erase); fuzzed at L1.
- [The embassy-net patch is a fork to maintain] → minimal diff, offered upstream; degradation path defined.
- [esp-radio at opt-level 3 grows the image] → measured (task 1.3) against the gate.
- [TLS will not fit the 4 MB gate with M1 + UI + MQTT] → Q3; no M1 action.
- [The L2 image carries `test-hooks` (and the esp32 `emu` image `emu-*`, which moves the console onto the controller's RX pin), release images do not] → default-deny guard in `build.rs` with three image kinds, `emu-*` only under `NOVA_IMAGE=emu` and never in a `test` image, bench tasks flash `test` images only, `$` replaced in the `emu` console; hooks behind the API guard.
- Residual, L2/L3 only (safety review 0.2): erase pause times and the RX overrun margin (128-byte UART FIFO ≈ 11 ms at 115200 baud); classic-ESP32 reads under churn; watchdog on silicon; Wi-Fi deaf for up to ≈ 400 ms per erase; controller (AVR) tolerance of a frame split by a park; `sequential-storage` behaviour on power cut and on a corrupted map; cross-core wake latency; picoserve WebSocket write timeout; Off stored within 1000 ms under garbage collection; 6 A heartbeat fallback timing.

## Migration Plan
- New crate; the spike stays frozen. M1 installs are by USB: `espflash` with the upstream 4 MB table, plus a `nova-nvs` provisioning image (AP password, optionally the home Wi-Fi). An upstream → Nova OTA switch boots and is marked valid (D9), but Nova then formats upstream NVS (§21.7 item 5), loses the upstream Wi-Fi settings and comes up AP-only with a password readable only on the GPIO16 console, so it is not a supported M1 install path (QB). There is no Nova OTA until the OTA change (Q2). Rollback: USB flash of the previous image; records decode or fall back per m1-config D4.

## Owner questions
- **Q1. AP password lifetime.** Recommended: random per unit, kept across factory reset like a printed label, rotated by re-flashing a `nova-nvs` provisioning image; on the LCD from M4. Real cost in M1: the password is known only from the `nova-nvs` output at USB flash time (keep it); a password generated on the device is readable only with a serial adapter on GPIO16. Alternatives: (b) show it on the LCD in M1 (an LCD request path in the RAPI link, on the safety path, ≈ 1 week, own safety review); (c) regenerate on factory reset (the unit then needs a USB re-provisioning after every reset).
- **QA. USB provisioning image as the M1 setup path.** Recommended: yes — `nova-nvs provision` prints the AP password and can pre-load the home Wi-Fi, so most installs never use the AP. Alternative: none that works on the real board without the LCD or a serial adapter.
- **QB. Upstream → Nova OTA switch in M1.** Recommended: accept USB-only first installs in M1 (with QA), and evaluate importing the upstream Wi-Fi settings in the OTA change, which owns switching anyway. Alternative: import the upstream SSID/passphrase before formatting (parse ESP-IDF NVS pages and upstream's keys: ≈ 1 week, a parser of untrusted flash data to fuzz, and upstream's key layout to verify).
- **QC. Bench go/no-go before groups 4–8.** Recommended: yes, as soon as the bench is available, flash the existing `spikes/fw-nostd` esp32 image on the 4 MB board (part of m0-foundations 5.3): it boots, core 1 polls RAPI, Wi-Fi joins. A failure there moves the runtime decision before most of this change is written.
- **Q2. OTA in M1.** Recommended: no OTA in this change; a separate change right after it adds installer-authenticated upload, Nova → upstream behind confirmation (§21.7 item 4), L2 scenario 13 and the QB import question, reusing D7 and D9. Alternative: fold it in here (+1 task group and a safety review of the upload path).
- **Q3. TLS on the 4 MB board.** Recommended: accept now that TLS/OCPP will probably be 16 MB-only (D14 arithmetic), decide at M6 with measured sizes; no M1 action. Alternative: reserve ≈ 400 KB now by capping M1 + UI + MQTT at ≈ 1.07 MB (likely forces the UI onto the FS partition on 4 MB, the plan's fallback).

### Owner answers (2026-12-09) — recorded, not yet applied to specs and tasks (task 0.3)
- **Q1:** the AP password defaults to `openevse` and can be changed in the configuration. This replaces the random per-unit password. The `provisioning` record, D8, D10, the `nova-nvs` password generation and the related spec scenarios must be revised.
- **QA:** a USB install is not required. A first install by OTA from an existing upstream firmware is a supported path.
- **QB:** the upstream → Nova switch over Wi-Fi is accepted. Importing the upstream Wi-Fi settings is wanted if feasible, but not required. With a known default AP password, a unit that loses its Wi-Fi settings stays reachable.
- **QC:** yes. The first bench run (2026-12-09) gave the following results:
  - *16 MB board, chip v3.0, upstream OTA to `fw-nostd` with TLS.* The image is accepted and boots, then panics in `esp_rtos::start_second_core`. esp-hal returns `CoreAlreadyRunning` because the APP CPU is left clock-enabled and not stalled at app entry, presumably by the upstream bootloader. The upstream bootloader then rolls back to upstream, which is D8 (d) observed. `fw-std` with TLS boots from `app1`.
  - *4 MB board, older chip (ROM "Jun 8 2016").* The upstream bootloader refuses the `fw-nostd` image with "Image requires chip rev". The cause is the esp-hal default `ESP_HAL_CONFIG_MIN_CHIP_REVISION` = 300 on esp32: the header reads min v3.0, while `fw-std` reads v0.0.
  - *USB flash of the merged image at 0x0 (board to confirm).* The ROM reports `flash read err, 1000`; the cause is not diagnosed.
  - The runtime decision (m0-foundations 6.2) now depends on support for chips older than v3 and on the APP CPU start fix.
  - *Second run, same day, on a 4 MB WiFi v1 board (ESP32 v1.0, serial access from the VM).*
    - The board's earlier "flash read err" came from an esp32s3 merged image written to it. A backup was made, and the upstream firmware is no longer on that board.
    - `fw-std` with TLS, flashed by USB (ESP-IDF 5.5 bootloader): Wi-Fi up, TLS OK with 72–80 KB free at the lowest, the image marked valid.
    - `fw-nostd` with TLS, sent by OTA from `fw-std`, needed three spike fixes:
      1. park the APP CPU before starting it;
      2. set the minimum chip revision to v1.0;
      3. give core 0 a 35 KB stack instead of 19 KB, by cutting the main heap from 52 to 36 KB (the measured high-water is 19,296 B).

      With these fixes: core 1 runs RAPI; Wi-Fi, MQTT and mDNS work; TLS OK with 33.7 KB free at the lowest; the image is confirmed valid once esp-storage parks core 1 for each write (the default refuses writes with `OtherCoreRunning`).
    - OTA `fw-nostd` → `fw-std` works (24 s).
    - A crashing image rolls back to the previous slot under the ESP-IDF 5.5 bootloader. This is not yet observed under the upstream bootloader on 4 MB.
    - Task 1.6 ports these fixes to `firmware/esp32`.
  - *Third run, same board, upstream v6.0.0 pre-release flashed by USB.* This release has the bootloader, partitions and app of `openevse_wifi_v1` (ESP-IDF 4.4.7), Wi-Fi set by the owner through its AP. m0 D8 (a)–(d) were observed on 4 MB, with the spike operated from the VM and the owner at the bench:
    - **(b)** upstream's `/update` accepts the `fw-nostd` image. v6 wants a raw body (`Content-Type: application/octet-stream`) and refuses multipart. The upload takes 76 s.
    - **(a)** the image boots under the upstream bootloader: core 1 runs RAPI, Wi-Fi and TLS work, and the image is confirmed valid.
    - **(d)** a deliberately failing image (panic at 10 s) is rolled back by the upstream bootloader to the previous Nova image. The spike's `/status` then names the aborted slot instead of the running one, which is a spike display bug.
    - **(c)** Nova's `/update` takes the upstream v6.0.0 app (1,848,192 B) in 36 s. Upstream boots and keeps its Wi-Fi settings, because the spike does not touch `nvs`.
  - *Fourth run, 16 MB board (ESP32 v3.0, 16 MB partition table, upstream `openevse_wifi_v1_16mb` v6.0.0 on ESP-IDF 5.5.5).* The same `fw-nostd` app image as on 4 MB gives:
    - **(b, a)** accepted by upstream's `/update` (71 s), boots and is confirmed valid; TLS OK with 41.7 KB free at the lowest;
    - **(d)** the fail-boot image is rolled back to the previous Nova image;
    - **(c)** Nova's `/update` takes the upstream 16 MB app (2,026,720 B) in 36 s, and upstream boots.

    So one Nova app image serves both layouts, because the table is read at runtime and `nvs` sits at 0x9000 in both.
  - *Same board, `fw-std` with TLS, the 4 MB build.* No 16 MB build is needed: ESP-IDF takes the flash size from the bootloader, not from the app header.
    - Upstream → `fw-std` by OTA: 71 s. It runs from `app1` at 0x650000, above 4 MB, and is confirmed valid; TLS OK with 59,996 B free at the lowest.
    - `fw-std` → `fw-std`, writing `app0`: OK.
    - `fw-std` → fail-boot image, writing `app1` above 4 MB: the image panics before confirming, and the bootloader rolls back to `app0`.
    - `fw-std` → upstream 16 MB app: 18 s, and upstream boots.
  - *Wi-Fi loss, `fw-nostd`, 16 MB board, phone hotspot as the AP (owner, 2026-12-09).* The D6 bar of 20 AP reboots is cut to 5 cycles: 5 are enough to show a per-reconnect leak, and the M1 soak covers rare failures.
    - The hotspot was off for about 20 s per cycle. The STA came back every time, with the same IP and within about 10–20 s; `sta_reconnects` reached 7, because two cycles needed a second attempt.
    - `free_heap` went 90,116 → 90,068 → 90,068 → 90,052 → 90,052 → 90,052 B: 64 B once, then flat, so no leak per reconnect. `min_free_heap` stayed at 40,580 B, set by the TLS probe at boot.
    - With the hotspot off for more than 60 s, the `nova-spike-setup` AP came up.
    - No controller was connected, so RAPI only timed out and RAPI latency under load is not measured here.
  - *RAPI latency, `fw-nostd`, test EVSE (16 MB board, ESP32 v3.0, controller 8.2.3.EU, RAPI 5.2.1, no vehicle), 2026-12-09.* The spike polls `$GV`/`$GS`/`$GG` from core 1 about every 2 s, so the nominal gap between frames is about 2,000 ms.
    - Boot, Wi-Fi join and one TLS session: worst round-trip 35 ms, worst gap 2,035 ms; no timeout.
    - Plus 60 s of parallel HTTP load from the LAN: unchanged (35 ms, 2,036 ms).
    - Plus an OTA upload aborted at 67 % (883 KB written to `app0`, sector by sector, with core 1 parked during each flash operation): worst round-trip 71 ms, worst gap 2,072 ms. So a flash write adds about 35 ms, far below the 2,000 ms reply timeout. The truncated upload was refused ("400 truncated body") and nothing was activated.
    - **Hang.** The next full upload (upstream v6.0.0, 2 MB) got no HTTP reply within 5 min. The board then answered nothing, not even ARP, until a power cycle.
      - It was not a panic: the spike's panic handler resets the chip.
      - Most likely cause: the deadlock that D7 alternative A0 predicts for `multicore_auto_park()` alone. Core 1 is stalled at an arbitrary point, possibly while it holds the global critical section or the scheduler lock, and a core-0 interrupt between park and unpark then spins on that lock forever. The window is small and the run made about 1,000 flash operations.
      - The spike has neither D7's `ParkedFlash` nor D9's watchdog (esp-hal leaves the watchdogs off), so the hang lasted until the power cycle.
      - After the power cycle, the same upload went through in 33 s and upstream v6.0.0 booted.
      - Consequence for M1: `ParkedFlash` (task 2.3) and the TIMG1 watchdog are required, not optional. An OTA-validated image that later hangs is not covered by the bootloader rollback.
    - Spike cosmetic bug: after a refused upload, `/status` still shows `ota_msg=uploading…`.
  - Not run, owner decision 2026-12-09:
    - `fw-std` under the 4 MB upstream bootloader (ESP-IDF 4.4.7). The 16 MB run used upstream's ESP-IDF 5.5.5 bootloader; this run is needed only if `fw-std` is chosen;
    - the Wi-Fi loss test on `fw-std`. Skipped. Under the D6 rule, `fw-std` is chosen only if `fw-nostd` misses a pass bar, so its result cannot change the decision. If `fw-std` is chosen, the M1 soak runs this test on the real firmware.
- **Q2:** OK, OTA goes in a separate change.
- **Q3:** TLS must stay possible on 4 MB, as upstream does today. The measured app images with TLS are `fw-nostd` 1,317,584 B and `fw-std` 1,240,480 B, both under the 1.4 MB bar.
- **Factory reset on a disabled controller:** accepted. A faulted controller is still refused.

## Open Questions
- Whether esp-emu keeps flash contents across a `--control-tcp` reset, and whether its DHCP server sends option 15 (recorded by tasks 8.1 and 4.2 or 8.2; they change only where a check runs, L2 or L3).
