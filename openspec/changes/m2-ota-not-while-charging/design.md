# Design: m2-ota-not-while-charging

## Context

See proposal.md. Owner idea of 2026-12-19:
1. refuse a Wi-Fi module firmware upload while a charge is in progress, since the upload ends in a restart;
2. hold a Nova-owned pause for the whole upload, through the single RAPI owner, released on failure or abort;
3. evaluate relaxing the upload heap reserve now that no charge can run during an upload.

This reverses `m1-ota` D5 owner answer Q1 ("Nova image in any charging state") for charges in progress. `m1-ota` D5 option B ("refuse every update while charging") was rejected then for blocking updates during long sessions. The owner now accepts that cost.

Verification levels: L1 host, L2 esp-emu esp32s3 with the relay and OpenEVSE_Emulator, L3 hardware (owner only). "Unverified" marks a claim that a group-0 probe settles before implementation.

Safety-relevant: RAPI pause and resume, persistence of Off, restart, comms loss. Flagged for `safety-reviewer` (tasks 0.6 and 8.3). Gate 0.6 verdict FIX (2026-12-19), folded in "Safety review 0.6" below; a short re-check closes it.

## Assumptions

| # | Fact the design relies on | Evidence |
|---|---|---|
| A1 | Gates are a closed enum of 6 in a `u8` bit set (`Gates`), listed in `Gate::ALL` order; a 7th gate fits | `crates/evse-core/src/constraints.rs:149-220` |
| A2 | A closed gate makes the resolver target `Pause`. The link sends `$FS` once per target change to an active controller (states 0x01–0x03, state A included), never to a fault state or 0xFF, and re-sends it when the controller is seen active again | `crates/rapi/src/link/reconcile.rs:15-31`, `:63-75`; spec charge-control "Pause from state A", "Local resume while Off" |
| A3 | A closing gate cancels a pending resume decision. Nova ends its own gate pause (`$FE`, or `$SB` under the boot lock) only after every gate has stayed open for the resume dwell (30000 ms) and after the minimum off time (30000 ms). It never ends a user pause, an external stop or mode Off this way | `crates/evse-core/src/charger/mod.rs:775-799`, `:1016-1040`; spec charge-control "Nova resumes only what it paused or the user resumes", "Minimum off time before a resume" |
| A4 | A resume command with a gate closed is refused `GateClosed(gates)`, which the API maps to 409 `gate_closed` listing them. A short press is refused with a "resume refused" button event. Off → Normal with another gate closed ends only a user pause | `mod.rs:958-982`; `crates/api/src/error.rs:189`; spec charge-control "Nova owns the controller button", "Off then Normal is a resume" |
| A5 | The state renders `paused_by: "gate"` for a Nova gate pause and the dwell after it, plus `closed_gates` by name. The OpenAPI gate enum is a closed list | `crates/api/src/state.rs:214-220`, `crates/api/src/render.rs:47-56`, `api/openapi.yaml:3063` |
| A6 | Precedent for a core-0 latch driving core 1 level-triggered: before each input call core 1 calls `charger.hold_local_resume(SLOTS.is_latched())` from the factory-reset latch. No message is sent, so none can be lost | `firmware/esp32/src/control.rs:191-215`; `mod.rs:257-287` |
| A7 | A Nova start, i.e. a new `Charger`, has no known previous state. A first reading of 0xFE (sleeping) latches an external stop, which only a resume decision ends (owner decision Q1). A user pause does not survive a Nova restart; it comes back as an external stop | `mod.rs:12-14`; `crates/evse-core/src/charger/run_state.rs:7-15`; spec charge-control "Sleeping controller at Nova start" |
| A8 | `ChargerState::pause_confirmed_at_ms` is the receive time of the latest reading when that reading shows 0xFE and came after the controller accepted Nova's latest run command, a `$FS`. It is `None` otherwise. The factory reset uses it as its pause proof | `crates/evse-core/src/charger/types.rs:240-247` |
| A9 | `ChargeStatus::Charging` means a fresh state reading of 0x03 with the link up. The status is `Unknown` before the first resync, while the link is down or on a stale reading | `mod.rs:1087-1117` |
| A10 | Upload order today: `admit` on the headers (latch, hub slot, early heap check), the PIN check, `Block::take` (heap rule again), then the body reader with 300 s total and 10 s idle bounds that start at its creation. Every refusal releases the latch by drop. From the switch request on, the `Upload` belongs to the `config` task. **Review 0.5:** the heap rule is checked at **three** sites, not two: `admit`, `Block::take` and the `config` task's `ota::start`, which checks `HEAP_RESERVE_BYTES` again for the boxed `Update` when the first sector arrives. The upload number (`mailbox.next_upload()`) is taken today **after** `Block::take`. The 300 s total is one timer created with the reader (picoserve 0.21.0 `with_different_timeout`), seen only by body reads: the `mailbox.sector` awaits between reads have no bound of their own | `crates/api/src/firmware_update.rs:140-183`, `:297-366`; `firmware/esp32/src/http/upload.rs:49-51`, `:150-200`, `:177-180`, `:229-238`; `firmware/esp32/src/ota.rs:16-21`, `:94-97`, `:263-264`, `:930-933`; `picoserve-0.21.0/src/request.rs:478-488` |
| A11 | Heap rule: `HEAP_RESERVE_BYTES` = `CACHE_HOT_RESERVE` (32 KB HTTP floor + HTTP headroom) + 24 hot lines × 512 B (12,288 B) + the cache slot table. Measured totals: work block 5,544 B + reserve 56,229 B = 61,773 B. Without the hot lines: 43,941 B reserve, 49,485 B in all | `firmware/esp32/src/ota.rs:88-101`; `firmware/esp32/src/storage.rs:238-256`; `m2-phases-energy-meter` design A16 |
| A12 | L2 heap ladder (esp32s3 `test`, station): free at rest is 63,996 B with 2 streams and 58,460 B with 3. An upload running costs 9,936 B. The 3-stream upload is a measured 503 `busy`. The lowest `min_free` is 52,084 B, over the 32,768 B floor. Owner requirement: an upload is admitted beside 2 streams | `m2-phases-energy-meter` design A16; `tests/l2/test_stream_heap.py` |
| A13 | Off latency behind a collecting store: 589 ms with the 24 lines and 1,041 ms with none (L2, `m1-ota` D7); not reproduced on this tree by probe 0.2 (492 ms and 538 ms, same method, not bisected). The uncached collecting store took 3,287 ms at rest on the classic chip (L3, `m1-config` D6). Specified bounds: 1000 ms with the 24 lines, 5000 ms "when heap is low" (owner decision 2026-12-12, provisional) | `openspec/changes/archive/2026-12-14-m1-ota/design.md:29`; `archive/2026-12-18-m1-config/design.md:103`; spec config "Settings survive a restart", "Storage latency when heap is low" |
| A14 | An Off applies to the charger without waiting for its store. Only its persistence is late | spec config "Off applies before it is stored" |
| A15 | During an update, the `config` task serves every due configuration `Op` before each update flash call, so an Off made before the switch is stored before the `otadata` erase | `m1-ota` D6 "Priority"; spec firmware-update "An Off during an update is stored within the configuration bound" |
| A16 | The restart waits at most 2000 ms for the observation, store and flush conditions. An unattended restart waits up to 60 s, "far above the 5000 ms of a degraded Off store". The last check runs after the log flush with no `.await` before the reset. The switch's restart is requested 3000 ms after the switch | `firmware/esp32/src/restart.rs:6-27`, `:65-71`; `crates/api/src/reset.rs:141-162`; `crates/nvs-map/src/ota_plan.rs:159` |
| A17 | esp-hal 1.3.0 has `#[ram(unstable(rtc_slow, persistent))]` statics. They are zeroed only when the reset reason is `ChipPowerOn` or unknown, and kept across `software_reset()`, watchdog resets and deep sleep. A brownout can leave garbage, so the data needs a check. Allowed types are `Persistable`, which includes `portable_atomic` atomics | `esp-hal-procmacros-0.24.0/src/lib.rs:97-121`, `src/ram.rs:199-203`; `esp-hal-1.3.0/src/soc/mod.rs:228-233`, `src/lib.rs:640-666` |
| A18 | **Probe 0.1 (2026-12-19), L1/L2; bootloader retention still unverified (probe 0.1b, L3).** esp-hal 1.3.0 places a `#[ram(unstable(rtc_slow, persistent))]` static in `.rtc_slow.persistent`, first in RTC slow memory: `0x50000000` on esp32 and esp32s3, `.rtc_slow.text/data/bss` empty. A non-`mut` `portable_atomic::AtomicU32` compiles with no `unsafe` in Nova's source (esp-hal implements `Persistable` only for `portable_atomic`'s atomics and arrays of them, so `firmware/esp32` adds the already-locked `portable-atomic =1.15.0`). `cargo test -p rapi --test unsafe_policy` passes, but it scans host members only, not `firmware/esp32`. The address was identical in eight builds (esp32 and esp32s3, two version suffixes, `force-single-core` on and off). Each persistent static is its own input section, so the order of two statics is the linker's: the address is stable only while the note is the **only** persistent static of the image (one array: `[AtomicU32; 2]` in the probe, `[AtomicU32; 3]` since review 0.6, D5), which `build.sh` checks (symbol at `_rtc_slow_persistent_start`, task 3.6). **esp-emu keeps the words** across the guest's `software_reset()` (installer restart) and across an OTA switch restart (image A writes, image B, another build, reads), and read-and-clear leaves zero for the next boot (L2, esp32s3; the classic chip is `nm` only). **Hardware (probe 0.1b, partial, L3, 2026-12-19):** the words survive the installer restart and the OTA switch restart on the 4 MB v1.0 board under the upstream 4 MB bootloader and on the test charger (16 MB, bootloader left by upstream v6.0.0). The first boot after an older image read random words, which the magic + complement check rejects. After an owner power cycle of the armed 4 MB board the words read zero (`reset_reason` 1). The 16 MB v3.0 dev board (IDF 5.5.5) is not run: owner decision, same behaviour | probe 0.1, branch `probe/m2-ota-not-while-charging` 6679c65c (`tests/l2/probe_0_1_rtc.py`); `esp-hal-1.3.0/src/lib.rs:649-666`, `soc/mod.rs:228-233`; probe 0.1b |
| A19 | The controller's `Sleep()` sets the pilot to steady +12 V (no PWM, so no vehicle can start charging) and opens the relay once the vehicle opened its contacts. The sleep is controller RAM state, so an ESP32 reset does not change it. The EV-connected flag stays valid while asleep (source read; L3 task 6.6 of `m1-ota` still open) | `../open_evse/firmware/open_evse/J1772EvseController.cpp:748-767`; `m1-ota` design "Controller vehicle flag", D5 "Open (L3 task 6.6)" |
| A20 | **Probe 0.3 (2026-12-19): controller L1 (source), simulator L2.** Controller: heartbeat expiry only lowers the current to the fallback, never sleeps, wakes or changes the state (`../open_evse/firmware/open_evse/J1772EvseController.cpp:2408-2426`). A sleeping controller wakes only by `$FE` (`rapi_proc.cpp:308-309`), a short press or menu exit (`main.cpp` ~2150, 2220) or its delay timer (`main.cpp:2334-2345`), all through `Enable()` (`:710-724`). Sleep is RAM state (`Sleep()` `:748-767`, no EEPROM): a controller reboot loses it, and nothing on the controller reacts to UART silence, so an ESP32 reset leaves it asleep. A plug-in while asleep stays 0xFE with the pilot at +12 V (`:748-752`, `:1484-1526`), so no state C; EV connected is `ECVF_EV_CONNECTED` 0x0100 (`J1772EvseController.h:110`). Not read: the `GetVFlags` mapping while asleep (L3 task 9.9). **Review 0.5 (L1, source):** the boot lock is compiled out of the default build (`open_evse.h:84` `//#define BOOTLOCK`); when built, `setup()` loops on `ProcessInputs()` (RAPI and button) until `$SB` clears it (`main.cpp:2503-2510`, `rapi_proc.cpp:490-499`, `J1772EvseController.h:453-460`), and Nova sends `$SB` only as a resume, which the gate refuses. `$FF B 0` is stored in the controller's EEPROM (`ButtonEnable` → `SaveEvseFlags`, `J1772EvseController.h:637-641`), and with the button disabled a press only sends `$AN` (`main.cpp:2179-2187`): while Nova owns the button, a press during an ESP32 restart cannot wake the controller. What a press does under the boot lock with the button **enabled** is not read (unverified, not relied on). Simulator, pinned `sha256:098acf70` (8.2.3), L2: `$FS` from A, B and C each give state 0xFE with the vflags frozen at their value before the sleep (`0000`, `0100`, `0140`, so the charging flag 0x0040 stays set after C); a plug-in while asleep stays 0xFE, never C. **Simulator gaps:** a vehicle plugged in during the sleep shows vflags `0000`, not 0x0100 (`evse.py:506-507,679-681`); the sleep survives `$FR` (`evse.py:446-`), while the real controller loses it; no button or delay-timer wake. Scenarios that need these are L3 (group 9) | probe 0.3, branch `probe/m2-ota-not-while-charging` 6679c65c (`tests/l2/probe_0_3_sleep.py`); explorer source reading |
| A21 | A foreign switch requires a fresh no-vehicle reading at identification and on a `$GS` sent after the final check began. Identification happens before any erase | spec firmware-update "Foreign images are switched to only with no vehicle connected", "The final vehicle check uses a reading taken after it began"; `ota.rs:29-35` |
| A22 | The web UI closes its own event stream before an upload, so the uploading page does not see the gate. Other clients (HA, a second viewer) do | spec web-ui "Firmware update closes the stream and shows its own progress" |
| A23 | `m2-mqtt-client` (local branch, not merged; re-read by review 0.5 at its commit of 2026-12-19 20:25): probe 0.1 found no MQTT client that fits beside 2 streams and an upload (F2 59,316 B < `need` 62,797 B), and **the owner chose rule 3: every upload ends the MQTT session** (D2 outcome, D5 "Yield"). The yield sits between the PIN match and `Block::take`. The upload sets a flag and waits up to 500 ms for the session's held bytes to reach 0, otherwise 503 `busy`. The session's socket is **aborted (RST) without DISCONNECT**, so the broker publishes the retained will `availability = offline` at once (L2 unverified, its task 6.5). A resume token rides in the `Upload` and is dropped on every exit before the switch. MQTT resumes only once the token is gone **and** no work `Block` or `Update` exists (its F1). A request refused before its PIN neither ends nor resumes MQTT (its I11). Only a settings change sends a DISCONNECT | `git show m2-mqtt-client:openspec/changes/m2-mqtt-client/design.md` D2 (outcome), D3 "Upload", D5 "Yield", I9–I11, A30 |
| A24 | `m2-ap-heap-on-demand` (shelved branch) returns about 6,204 B to a station-only unit. While the access point is off, it keeps that much free above the HTTP floor for every HTTP client allocation | `git show m2-ap-heap-on-demand:openspec/changes/m2-ap-heap-on-demand/proposal.md` |
| A25 | Supervision restarts the firmware when the network core makes no progress for 5 s and when the control core makes none for 10 s | spec firmware-runtime "Supervision restarts a hung or crashed firmware" |
| A26 | Estimated upload time: about 45 s for a 935 KB Nova image (estimate, L3 not recorded) | `m1-ota` D6 "Timing" |
| A27 | `api::queue::Slots` is the cross-core table that core 1 already reads before each input call (`SLOTS.is_latched()`). Its `Table` holds the factory-reset latch and `switched` under one critical section, and `is_switched()` is public. The `api` crate can therefore own a hold field there and clear it from a token's `Drop`, whereas a firmware static in `shared.rs` cannot be reached from `api` | `crates/api/src/queue.rs:122-132`, `:202-227`; `firmware/esp32/src/control.rs:190-193` |
| A28 | Freshness: core 1 publishes the snapshot every 500 ms, and consumers accept it up to `SNAPSHOT_MAX_AGE_MS` = 1000 ms. The state reading behind `status` stays fresh for 15000 ms (3 `$GS` periods of 5000 ms). State changes also arrive at once as `$AT` | `crates/api/src/state.rs:292-295`; `crates/evse-core/src/charger/inputs.rs:7-29` |
| A29 | `pause_confirmed_at_ms` is recomputed on **every** state reading, because `Observed` carries its receive time. So it keeps advancing while Nova's latest run command of this controller boot is an accepted `$FS`: a mode Off, a user pause or a gate pause that Nova sent earlier gives a fresh proof at the next reading. An external stop never gives one. A reading can be asked for at once through the existing `STATUS_REQ` → `request_status_now` path (used by the foreign final check). Without it, the next `$GS` can be up to 5000 ms away, beyond the 3000 ms proof wait | `crates/rapi/src/link/snapshot.rs:7-10`; `crates/evse-core/src/charger/mod.rs:668-706`, `:213-216`; `firmware/esp32/src/shared.rs:70-90` |
| A30 | The patient restart needs a `config::wifi::UnattendedRestart` token, which only the `config` crate can make. The restart task reads the kind once, when it wakes. The switch's own request is a plain `restart::request()`, and `POST /installer/restart` is refused only while a factory reset pauses the charger, not in `Switched` | `crates/config/src/wifi/join.rs:49-60`; `firmware/esp32/src/restart.rs` `request_unattended`, `restart_task` (`:300-309`); `firmware/esp32/src/ota.rs:768-770`; `crates/api/src/reset.rs:84` |
| A31 | Time from a Nova boot to its first state observation (resync) is about 1–5 s (design estimate, **unverified**; task 6.6 records it at L2 and 9.1 at L3). The hint bound of D5 (15000 ms) rests on it | **Measured at L2 (task 6.6, 2026-12-20): 33 ms** (boot at 94 ms, link up and first `Status` at 127 ms; esp-emu's link is instant), far under the third of `HANDOVER_MAX_MS` the task requires (5000 ms). The real figure is task 9.1 (L3) |
| A32 | **Review 0.6.** Every switch, a foreign-confirmed one included, sets `switched` through `Upload::switch` → `Slots::enter_switched`, and only a restored switch clears it. The switch's `otadata` entry comes from `switch_entry`: its sequence is in `SwitchEntry.bytes[..4]`, at least 1, never `0xFFFFFFFF`, and above every CRC-good entry, so two switches never write the same sequence unless `otadata` is erased in between. The entry is in hand where `begin_switch` calls `Upload::switch` | `crates/api/src/queue.rs:214-227`; `crates/api/src/firmware_update.rs:249-263`; `crates/nvs-map/src/otadata.rs:531-553`; `firmware/esp32/src/ota.rs:665-666`, `:695-700` |
| A33 | **Review 0.6.** At boot, `self_mark_at_boot` reads both `otadata` entries and computes `layout.standing(&entries, running)`. `Standing::own.seq` is the sequence of the entry that selects the running slot, `None` when no entry does (USB flash, torn or unreadable `otadata`, no OTA layout). The self-mark writes only the state word, never the sequence. Order in `main`: `storage::boot` (which runs the self-mark) → `control::build` (`Charger::new(cfg, settings)`, which takes no clock today) → the RAPI UART is created on the control core inside `run_control`. So a value computed between the first two exists before the `Charger` and before any RAPI frame can be written | `firmware/esp32/src/validity.rs:538-567`; `crates/nvs-map/src/otadata.rs:311-371`, `:408-418`; `firmware/esp32/src/storage.rs:61-70`; `firmware/esp32/src/main.rs:203-206`, `:132-137`, `:238-263`; `firmware/esp32/src/control.rs:57-61`; `crates/evse-core/src/charger/mod.rs:158` |
| A34 | **Review 0.6.** `after_log_flush` returns `Reset` without calling `settled_now` when the wait before the flush gave up at its bound, so restart condition (4), every applied command published, is not checked again on that path. `Slots::runs_published` is that condition. A command queued and not yet applied is a slot in state `Open`; `Slots::run` applies it on core 1. Handlers submit on core 0's executor, and the last check has no `.await` before the reset | `crates/api/src/reset.rs:319-333`; `firmware/esp32/src/restart.rs:15-27`, `:300-331`; `crates/api/src/queue.rs:77-82`, `:273-318` |
| A35 | **Review 0.6.** The debug console's `ConsoleCommand::Disable`, `Enable` and `Restart` are `$FD`, `$FE` and `$FR`. `console_check` judges every console set at submit and again at the link's pick. It refuses every set with `Busy` while `ConsoleLimits.reset_latch` is set, which `Charger::console_limits` fills on every turn. A console `$FE` under a Nova pause wakes the controller until Nova reads it back and pauses it again. Console state refusals are 409 `command_refused` with a reason from a closed enum | `crates/rapi/src/console.rs:37-57`; `crates/rapi/src/link/console.rs:66-81`, `:85-107`, `:695-706`; `crates/evse-core/src/charger/mod.rs:440-455`; spec debug-console "Console state guards are checked when sent", "Console resume under a pause is read back", "Resume against a pause"; `api/openapi.yaml:4591-4620` |
| A36 | **Review 0.6.** `ChargerState::button_owned`: `$GE` shows the button disabled (`$FF B 0`), so presses arrive as `$AN`. Nova requests `$FF B 0` after each resync. Under a pause a short press acts as a resume, which a closed gate refuses, and a long press is only reported | `crates/evse-core/src/charger/types.rs:238-239`; spec charge-control "Nova owns the controller button" (`openspec/specs/charge-control/spec.md:115`), "Long press" |
| A37 | **Review 0.6.** `RunLatches::sleep_reported_while_down` latches an external stop for a 0xFE reading received while the link is down, unless Nova's own `$FS` is still unsettled. A fresh `Charger` has sent no `$FS`, so a first 0xFE `$AT` received before the resync is an external stop | `crates/evse-core/src/charger/run_state.rs:169-189` |
| A38 | **Review 0.6.** The `test` image has a `POST /debug/panic` hook (HTTP task or control turn) for L2 crash tests | `firmware/esp32/src/hooks.rs:15`, `:1166-1174`; `tests/l2/test_hooks.py:508` |

## Goals / Non-Goals

**Goals**
- No Nova upload starts while a charge is in progress, and no charge starts while a Nova upload runs.
- The hold is always released: by drop on every end, by a bound if the drop never happens, and across the restart by a hand-over that fails safe.
- A charge that the update held resumes on its own after the update, through the existing resume rules.
- An upload fits beside 2 streams and an MQTT session, without weakening the Off guarantees beyond bounds the owner already accepted.

**Non-Goals**
- Deferring the restart until a charge ends.
- A hand-over after unplanned resets.
- Changing upstream hand-over (foreign images).
- MQTT behaviour, which belongs to `m2-mqtt-client`.

## Decisions

### D1. What "charge in progress" means

The upload is refused 409 `charge_in_progress` when the latest charger snapshot is within its maximum age (`SNAPSHOT_MAX_AGE_MS` = 1000 ms, A28), the link is up, and `status` is `charging`: a state 0x03 whose reading is within its own 15000 ms age (A9, A28). State changes arrive at once as `$AT`, so the status follows the end of a charge without waiting for the next `$GS`.

| State at admission | Verdict | Why |
|---|---|---|
| C, charging | **409 `charge_in_progress`** | the owner's rule |
| B, vehicle connected, awake | accepted, held | no current flows. The hold stops a start, and the hand-over (D5) resumes after the update |
| Asleep (user pause, Off, external stop, Nova gate), with or without a vehicle | accepted | nothing can start without a resume decision, which the gate refuses |
| 0x00 under the boot lock, fault, 0xFF | accepted | no charge. The hold acts once the state allows it |
| Unknown (link down or syncing, stale reading, stalled core) | accepted, hold unproven | an update is also the repair path of a broken link, and a restart cannot make an unknown state worse than today. The full reserve applies (D7) |

The check uses `status` only: no extra freshness rule and no new reading. **Rejected:** refusing on `vehicle_connected` as foreign images do. Owners who leave a car plugged in would have to unplug for every update. The owner confirmed this (Q3, 2026-12-19).

### D2. The update hold is a gate (`firmware_update`)

- New `Gate::FirmwareUpdate`, appended to `Gate::ALL`. Wire name `firmware_update`, reason "firmware update".
- **Input.** The hold is a field of the cross-core `api::queue::Slots` table (`update_hold: u32`, 0 = none, else the upload number), set and cleared only by the `HoldToken` (D3, D4) under the table's critical section (A27). It is not a firmware static, because the token lives in `api` (L1-testable) and must clear the cell in its `Drop` (review 0.5). Before each input call, the command runs included (`SLOTS.run`), core 1 calls `charger.hold_for_update(now_ms, SLOTS.update_hold())`, as it does for `hold_local_resume` (A6). Raising the hold signals `CORE1_WAKE`, so core 1 applies it at once rather than at its next deadline. It is level-triggered: no command, no queue, no reply to lose.
- **Charger.** `hold_for_update` keeps `(number, first_seen_ms)`. The gate is closed while `number != 0` and `now_ms - first_seen_ms < HOLD_MAX_MS` (400,000 ms). A new number restarts the clock. An expired hold logs a warning once and stops closing the gate. The state echoes `update_hold: Option<{ upload, since_ms }>` for the proof (D7).
- **Effect.** It is the existing gate path, with nothing new on the link:
  - target `Pause`, so `$FS` as the next control frame to an active controller, state A included (A2), and again if the controller wakes (button, delay timer, controller reboot `RebootResend`);
  - resume commands get 409 `gate_closed` [`firmware_update`];
  - a short press gets a "resume refused" event;
  - a pending resume decision is cancelled (A3, A4);
  - the debug console's `$FE`, `$FD` and `$FR` are refused 409 `command_refused` with reason `firmware_update` (review 0.6, below).
- **Debug console (review 0.6).** A console `$FE` under a Nova pause wakes the controller until Nova reads it back and pauses it again (A35): a vehicle in B could close its relay for that exchange, which I1 forbids. `$FR` reboots the controller awake. `$FD` leaves it disabled (0xFF), a state that neither the proof (D7) nor the note (D5) knows. So while the gate `firmware_update` is closed within its bound, `Charger::console_limits` sets a new `ConsoleLimits.update_hold`, and `console_check` refuses those three with the new `ConsoleRefused::FirmwareUpdate`, right after the factory-reset latch check. That check runs at submit and again at the pick (A35), so a hold raised between the two also refuses. The API answers 409 `command_refused` with reason `firmware_update`, not `gate_closed`: every console state refusal has that one shape, and the console client handles a single code. Reads, `$FS` and `$SC n V` stay allowed: none of them wakes the controller, and under a pause `$SC n V` already needs a confirmed sleep. **Rejected:** a carve-out of the console from I1. It is installer-only, but nothing during an upload needs it, and the refusal costs one enum value.
- **Release.** The gate reopens. Nova's own pause then resumes after the dwell and the minimum off time. A user pause, an external stop or mode Off stays (A3).
- **RAPI.** No new command. The only frames are the existing `$FS`, `$FE`, `$SB` and `$SC n V` of the pause path. None of `$SC n M`, `$FF <safety> 0`, `$Z0`, `$FF E`, `$FC`.
- **Why a hold in state A too.** The vehicle never sees PWM during the upload, so no charge can start. That is a guarantee, not a race.
  - **Rejected:** close the gate only once a vehicle is present. This avoids touching the controller in the common case. But between the `$AT 02` and the `$FS`, a fast vehicle can reach state C (one RAPI exchange, up to 2000 ms with a command in flight). The gate's closure would also depend on a presence reading that can be unknown.
- **Rejected: a dedicated RAPI path or a new `Command`.** A command can be lost or answered 504 (`firmware-runtime`), so its release would need its own guarantee. The gate reuses every rule of the pause path, which is already proven at L1/L2.

### D3. Admission order and the time-of-check window (Nova uploads)

1. `admit` on the headers (unchanged order), plus `charge_in_progress` after `image_not_confirmed` and before the hub slot. This is a cheap early refusal: no PIN attempt is counted and the body is drained as for every refusal before it. The early heap check uses the **held** figure (49,485 B, D7), the least an upload can need; the decisive check comes at step 5.
2. The PIN check (unchanged).
3. **Check again** `charge_in_progress` on the latest snapshot. If charging: 409, with no failed attempt counted and nothing written. This comes before the MQTT yield, so the refusal neither ends nor resumes MQTT (A23, its I11).
4. **Raise the hold:** take the upload number (`mailbox.next_upload()`, moved before `Block::take`, A10), then `Slots.update_hold = number` through a `HoldToken` that the `Upload` owns, then `CORE1_WAKE`. Its drop clears the cell when the latch is released. Steps 3 and 4 run in **one synchronous step**, with no `.await` between the check and the raise.
5. **Proof wait** (D7), at most `PROOF_WAIT_MS` = 3000 ms. Then the MQTT yield of `m2-mqtt-client` (≤ 500 ms), if it has landed (D9). Then `Block::take` with the held or the full reserve: 503 `busy` if it fails. The chosen reserve travels with the upload to `ota::start`, the third heap check (A10). A held upload must not be refused there with the full figure.
6. Body, flash and switch, unchanged (`m1-ota` D3–D7).

**Window.** The step-3 snapshot is at most `SNAPSHOT_MAX_AGE_MS` = 1000 ms old, normally under 500 ms (A28). Core 1, woken by `CORE1_WAKE`, applies the hold within one turn. A charge that starts inside that window is paused by the hold, like a vehicle plugged in during the upload. The installer is not refused, since the snapshot showed no charge.

**A 503 after step 4** (heap at `Block::take`, the yield's 500 ms, or `ota::start`) releases the hold. It still costs one `$FS` and, after the dwell and the minimum off time, one `$FE`: a vehicle in B waits at least 30 s for nothing. This is accepted. The early check at step 1 keeps it rare, and probe 0.2 saw it only beside 3 streams under traffic.

**Rejected:** raise the hold first, then refuse if a reading after it shows a charge. That would pause a running charge for an upload that is then refused. Nova's own resume then waits out the dwell and the minimum off time, a stop of 30 s or more for nothing.

**Uploads with `confirm=foreign-image`** take no hold and keep the full reserve at step 5. The early check uses the held figure for every upload, so a foreign upload can get its 503 `busy` after the PIN. Their switch follows the no-vehicle final check (A21) whatever image they carry, so a Nova image sent with the flag cannot restart into a charge. Upstream thus never inherits a controller that Nova put to sleep (`m1-ota` D5: upstream's handling of a sleeping controller is not characterised).

### D4. The hold is always released

| Path | Mechanism | Level |
|---|---|---|
| Any refusal or error before the switch (401/403/409/413/415/422/503, `storage_error`, `invalid_body` on stall or 300 s), client gone (future dropped), switch restored | `HoldToken` dropped with the `Upload`, in the same step as the latch (`UpdateGuard`) | L1 token, L2 per path |
| Switch done (or `Unrestored`) | Kept until the reset. The hand-over decides what the new image does (D5) | L1, L2 |
| A drop that never happens (bug, wedged `config` task) | Core 1 stops honouring a number it first saw more than `HOLD_MAX_MS` = 400,000 ms ago. Budget of a slow but healthy upload, from the raise: proof wait 3 s, MQTT yield 0.5 s, body 300 s (one deadline from the reader's creation, A10), then the last sector and the switch. Those are not under the reader's deadline and each flash call may wait for a due store: estimated ≤ 10 s; **measured at L2 (task 6.4, 2026-12-20): 43 ms** from the `written and verified` line to the restart request (42 ms with no vehicle, 0 to 1 ms after the switch; the last body byte itself is not logged, so this is the tail after it). Then the restart request 3 s and the patient restart wait ≤ 60 s (D7): about 377 s in all, 23 s under the bound | L1 |
| Bound expires after the switch, before the reset (only if the budget above is overrun) | The gate reopens. Nova's own pause still needs the dwell (30 s), so the reset normally comes first. The note follows the D5 rule on the snapshot of the last check: `Nova(Gate)` while the dwell runs gives a note, and a resume under way gives none, hence an external stop | L1 (1.2) |
| Network core hung | Supervision restarts within 5 s (A25). RAM is lost, so the hold is gone | existing |
| Any reset | The cell is RAM: gone. The controller may still sleep. Without a note that is an external stop (A7) | L2, L3 |

### D5. Hand-over across the restart (the note)

**Problem.** A successful update restarts while the hold keeps the controller asleep (A19). A fresh Nova latches a sleeping controller as an external stop (A7). Without a hand-over, **every** update would leave the charger asleep until the user resumes, even with no vehicle.

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. Note in RTC slow memory, written on the switch's restart, read and cleared at boot (chosen)** | One persistent static (3 words, review 0.6), two decision functions (L1), a start hint in the `Charger` | Retention unverified under the upstream bootloaders (probe 0.1). A lost note fails safe: external stop | Nothing |
| B. Release before the restart: open the gate, wait for Nova's `$FE`, then restart | No new memory | The restart waits ≥ 30 s (dwell). With a vehicle it restarts into the charge just resumed, which defeats the purpose | — |
| C. Refuse the switch when the hold stopped a vehicle (no memory) | Small | The upload is wasted, and the vehicle waits out the dwell. Worse than no hold at all, where the vehicle keeps charging and only the final check refuses | — |
| D. Note in `nvs` | No new memory kind | A flash write on the restart path, and a record kind older images do not know: they would treat the record as unreadable and not mark themselves (A11 of `m2-mqtt-client`) | Record-kind budget |

**Rules of A.**
- **Format (review 0.6, finding 1).** One `static HANDOVER_NOTE: [portable_atomic::AtomicU32; 3]` in `#[ram(unstable(rtc_slow, persistent))]`, 12 bytes, still the only persistent static of the image (A18; `build.sh` checks its address, task 3.6). Words: `[NOTE_MAGIC, seq, !(NOTE_MAGIC ^ seq)]`, where `seq` is the `otadata` sequence that the switch of this update wrote (A32). `NOTE_MAGIC` is a new constant, different from probe 0.1's words (`0x4e4f54xx`), so a probe image's leftovers on a bench board never pass. Zeros are the cleared note (word 0 is not the magic). RTC slow memory is used, not fast, because the classic ESP32's RTC fast memory belongs to the PRO CPU only; this is from the TRM and confirmed by probe 0.1.
  - **Why bind the note to its switch.** A note with magic and complement only is valid for whichever image boots next. Review 0.6 found the path: this change's image uploads an older Nova image (today's `main`) under the hold, which writes a note; the older image neither reads nor clears it; days later the user pauses; an OTA back to this change with no power cycle boots an image that reads the old note, sees 0xFE first, and resumes the user's pause with `$FE`. With the sequence, the later switch wrote a higher sequence than the one noted (A32), so the note no longer matches the entry the new image booted from.
  - **Rejected: an image-hash prefix.** The boot would need an extra flash read of the image's hash, and the same image installed twice has the same hash, so a stale note for a re-installed image would still pass. The sequence names the switch, not the image, and both ends already have it in hand (A32, A33).
- **Write.** The `Slots` table gains `handover_seq: u32` (0 = none). `enter_switched(seq)` sets it, in the same critical section as `switched`, only when the switching `Upload` owns a `HoldToken`, so a switch carrying `confirm=foreign-image` sets `switched` (A32) with `handover_seq` 0. `leave_switched` clears both. `begin_switch` passes the sequence of the `SwitchEntry` it holds (A32). The note is written by the restart's last check, after the log flush and with no `.await` before the reset (A16), on **both** paths that end in a reset: settled, and given up at the bound, where `after_log_flush` does not call `settled_now` (A34, review 0.6 finding 2). That check first reads, in one `Slots` critical section, a view `{handover_seq, runs_published, no slot Open}`, then the latest snapshot, then calls `handover_note(&snapshot, now_ms, view) -> Option<u32>`. The note gets `[NOTE_MAGIC, seq, !(NOTE_MAGIC ^ seq)]` only if all of these hold, otherwise three zeros:
  1. `handover_seq != 0`: a switch by a held Nova upload. A restart before any switch, a factory reset's included, and a foreign-confirmed switch write zeros.
  2. `runs_published` and no slot `Open`. Every command core 1 applied is in a published snapshot, and none is queued and not yet applied. Read before the snapshot, so that snapshot holds every applied command. No new command can be queued after that: handlers submit on this core's executor, which does not run again before the reset (A34). Without this rule, the give-up path could hand over a snapshot that misses a user pause or an Off just applied.
  3. The snapshot is at most `SNAPSHOT_MAX_AGE_MS` old (A28; review 0.5: a stalled core 1 must not hand over a stale view).
  4. It shows the link `Up` and `status == paused` with `paused_by == Nova(Gate)`. That excludes mode Off, a user pause, an external stop and an unknown state, by the precedence of `paused_by` (`mod.rs:1042-1074`). Any Nova gate pause qualifies, not only `firmware_update`: it is Nova's own pause either way, and the new image re-closes its own gates (the heartbeat gate is closed at boot until verified).
  5. It shows `button_owned` (A36; review 0.6 finding 3, adopted). See the residual below for the cost.
  6. It shows `pause_confirmed_at_ms.is_some()`: a reading of the sleeping controller after the controller accepted Nova's latest run command, a `$FS` (safety review 8.3 LOW-1: an external stop whose user resume the controller refused with `$NK`, then the hold's `$FS`, is adopted as Nova's gate pause until the next reading latches the stop again, and that reading is the first that could confirm the pause; L1 `scenario_no_note_for_an_external_stop_after_a_refused_resume`). `is_some()`, not `>= update_hold.since_ms`: the confirmation already exists only while that `$FS` is the latest run command, the stronger form closes no further case and would refuse a gate pause the expired hold no longer echoes. Cost: a second update while a handed-over pause is still unconfirmed in the new boot (no `$FS` of its own answered and read yet) writes no note, so the next image sees an external stop for the user to resume (safe side). **Residual (8.3 re-check, LOW):** the rationale holds for a `$FE` that got a final answer (`$OK` or `$NK`). If its reply is lost (Unconfirmed) and the hold's gate cancels the resume before the link re-sends it, nothing re-latches the external stop: the next sleeping reading confirms the adopted pause and rule 6 passes. This attribution predates this change (the old image would send `$FE` too once the gate reopens), needs a lost reply plus a hold inside the resend window, and is left to a charge-control follow-up (a cancelled resume whose `$FE` has no final answer should re-latch the stop on the next sleeping reading).

  Every restart of an image with this change writes either the note or zeros. Nothing else writes the words.
- **Read.** In `main`, after `storage::boot` returns and before `control::build` creates the `Charger` (A33). The self-mark inside `storage::boot` returns `Standing::own.map(|o| o.seq)`, carried out in `Storage`. `main` reads the three words, writes three zeros, then calls `note_valid(words, own_seq) -> bool`. It is true only if word 0 is `NOTE_MAGIC`, word 2 is `!(NOTE_MAGIC ^ word 1)`, word 1 is not 0, and `own_seq == Some(word 1)`. A valid note gives `StartHint::UpdateHandover`. The log line is `boot: hand-over note <valid|none|stale>`, where `stale` means magic and check pass but the sequence does not match. The RAPI UART does not exist yet: it is created on the control core inside `run_control`, after this (A33). So no Nova frame can reach the controller before the note is decided.
  - Power-on is zeroed by esp-hal (A17).
  - A brownout or a watchdog leaves at most the previous boot's note, which that boot cleared at its start if it got that far.
  - **Older images** (today's `main` and every image before this change) neither read, clear nor write the words (probe 0.1b: they leave random words). A note left for such an image stays in RTC memory until an image of this change boots. That image accepts it only if it booted from the very entry the note names, and every later switch writes a higher sequence (A32): `stale`, then an external stop.
  - **A panic before the read.** If it comes before the self-mark, the same image boots again from the same entry: the note is still valid, and no Nova frame reached the controller in between, so its sleep is still the update's. If it comes after the self-mark, the bootloader boots the previous image, whose entry has another sequence: `stale`, then an external stop. Both are safe.
- **Effect in the charger.** `StartHint` is given with the `now_ms` of the `Charger`'s creation, for example `Charger::new(cfg, settings).with_start_hint(hint, now_ms)`. `Charger::new` has no clock today (A33), and the `HANDOVER_MAX_MS` clock starts there (review 0.6 finding 4). The first state observation after start decides. If it is a reading received with the link up that shows 0xFE, and the hint is present, no external stop is latched. Nova's own gate pause is set instead (`nova_paused`), with cause gate. `$FE` follows by the existing rules: not before the minimum off time from Nova's start (30 s) and not before every gate (the heartbeat included) has stayed open for the dwell. The hint is discarded by any of:
  - a first observation of anything else;
  - a first 0xFE received while the link is down (an `$AT` before the resync): `sleep_reported_while_down` latches an external stop anyway, since a fresh `Charger` has no unsettled `$FS` (A37);
  - a controller reboot seen or detected before it;
  - **no first observation within `HANDOVER_MAX_MS` = 15000 ms of the `Charger`'s creation** (review 0.5, value accepted by review 0.6). Without this bound, a link down at boot would keep the hint for hours, and a sleep the controller's delay timer made in the meantime would be resumed as Nova's. The value is about 3× the expected resync time (A31, unverified), and task 6.6 records the real one.
- **Unplanned resets** (panic, watchdog, brownout, power cut, an installer restart before the switch, a factory reset) write no note. A controller left asleep is an external stop: the user resumes. The owner accepted this conservative choice (Q1, 2026-12-19).
- **Foreign images** ignore the note. A later Nova image rejects it as `stale` (above), which gives an external stop.
- **Residual.** Between the last check and the new image's first reading (1–5 s expected, at most `HANDOVER_MAX_MS`), the controller is already asleep. The note needs `button_owned` (rule 5), and while Nova owns the button (`$FF B 0`, kept in the controller's EEPROM, A20), a press only sends `$AN`, which nobody answers during the restart. A press cannot wake the controller. What remains is a wake followed by a new sleep, both by the controller's own delay timer, inside the window. That would be resumed wrongly. A single wake is harmless: the reading then shows the controller active and the hint is discarded. Accepted, and flagged to `safety-reviewer` (gate 0.6 accepted it).
  - **Cost of rule 5.** A controller that refuses `$FF B 0`, or one whose `$GE` has not confirmed it since the last resync, gets an external stop after **every** update: the user resumes, as today without this change. Whether the bench controllers accept `$FF B 0` is unverified here; task 9.10 shows `button_owned` on the test charger. **Revisit** if a field controller is reported that refuses it: the architect and the owner decide then.
  - **Erased `otadata`.** If `otadata` is erased (a USB reflash that erases it) while a note waits for an older image, a later chain of switches by older images could write the noted sequence again, with no power cycle in between. Accepted: it needs a USB reflash on the bench and older images only.

### D6. What users and clients see

- During the hold:
  - `status: paused`, `paused_by: gate`, `closed_gates` ⊇ `["firmware_update"]`;
  - `firmware_update: {received_bytes, total_bytes}` (unchanged);
  - a resume gets 409 `gate_closed` with `gates: ["firmware_update"]`;
  - status and gate events on the stream (existing change-only events).
- After a hand-over: `paused_by: min_off_time` or `gate`, with `resume_at`. The status is `charging` once the controller reports 0x03.
- Without a hand-over: `paused_by: external`, and the user resumes.
- The UI names the gate and explains 409 `charge_in_progress`. The uploading page has closed its stream (A22), so HA and other viewers see the gate, not the uploader.
- MQTT: see D9.

### D7. Heap reserve: relax conditionally (verdict)

**Does the Off bound still matter while the hold is in force?** The reserve exists only for the *persistence* latency of an Off behind a collecting store (A11, A13). The Off's *effect* never waits for a store (A14).

| Case | Does the Off persistence bound matter? |
|---|---|
| Hold proven (controller asleep after Nova's `$FS`), ESP32-only reset before the store | No charge either way: the controller stays asleep and, with no note, the new boot latches an external stop |
| Hold proven, full power cut before the store | **Yes.** The controller reboots fresh and Nova boots with the stored Normal. That is the exposure the owner already accepts under low heap (5000 ms) |
| Hold proven, planned restart at the end | Covered if the restart waits for the store: the switch's restart waits like an unattended restart (≤ 60 s, A16), so an Off made after the switch is stored first. An Off made before the switch is served before the switch (A15) |
| Hold not proven (link down, syncing, fault, proof timeout) | **Yes, fully.** The controller may be charging, so the full reserve is kept |
| Pause not yet acknowledged at the heap decision | Same as not proven: full reserve |
| Release path (failure) | The Off is applied (no `$FE` in mode Off). Its persistence matters as without an update. The work block can outlive the token by the flash call in flight, until `forget_ended` frees it (`m2-mqtt-client` F1). The dwell keeps any resume at least 30 s later, so no charge runs under the held reserve |
| Hold proven, then the controller reboots during a link cut (review 0.5) | The controller comes back awake, and with no link Nova cannot send `$FS`, so a vehicle may charge under the held reserve. An Off cannot reach the controller before the link returns. Its persistence is bounded by 5000 ms. Accepted: it needs a link cut, a controller reboot and an ESP32 reset inside that 5 s |
| 409-refused path | No work block, nothing to reserve |

**Verdict: relax conditionally.**
- **Proof.** A snapshot that echoes this upload's hold (`update_hold.upload == number`) and has `pause_confirmed_at_ms ≥ update_hold.since_ms`: a reading of 0xFE, received after the hold was applied, while Nova's latest run command is an accepted `$FS` (A8, A29). This also proves a controller that Nova had already paused (mode Off, user pause, another gate), since every new reading refreshes the confirmation. An external stop never proves, so it keeps the full reserve. Once the snapshot echoes the hold, the wait asks core 1 for one reading through the existing `STATUS_REQ` path. Otherwise an already sleeping controller would give no reading before its next `$GS`, up to 5000 ms (A29, review 0.5). The wait polls the snapshot for at most 3000 ms (one `$FS` reply timeout of 2000 ms plus a reading) and ends early on proof.
- **With proof:** `HEAP_RESERVE_HELD_BYTES` = `CACHE_HOT_RESERVE` + the cache slot table = 43,941 B (A11 arithmetic, asserted at compile time). An upload then needs **49,485 B** instead of 61,773 B.
- **Without proof:** today's 56,229 B reserve.
- **Margins (L2, probe 0.2, 2026-12-19, esp-emu; arithmetic and measurements agree):**
  - need with proof: 5,544 + 43,941 = 49,485 B (61,773 B today), 12,288 B less; `HEAP_RESERVE_HELD_BYTES` = 43,941 B is asserted at build time against `HEAP_RESERVE_BYTES` minus the 24 hot lines (56,229 B); `test esp32s3` +64 B;
  - 2 streams: 63,996 B free → 14,511 B over the need (2,223 B today, and with the full reserve a 503 `busy` was seen once with one request in flight). Upload running: 54,060 B free, `min_free` ≥ 51,084 B;
  - 3 streams: 58,460 B → 8,975 B over. Admitted in 3 of 3 clean runs, but in 7 of 13 attempts with other traffic: beside 3 streams the upload **may** be admitted, it is not promised (otherwise a clean 503 `busy`). Upload running: 48,524 B free and `min_free`, over the 32,768 B floor;
  - an Off during an update behind a collecting store, natural cache, 2 or 3 streams: `min_free` ≥ 41,324 B with the Off the only request during the store. With 4 extra sequential requests during the store, one run in six read 30,756 B, 2,012 B under the floor (R7).
- **The cache degrades gracefully.** It takes hot lines only when free heap allows them (`storage.rs:276-291`). With 2 streams and an upload it still serves 260–279 lines' worth of the store's reads from cache, with 3 streams 350–392; the 24 lines are not all kept, which is accepted.
- **Off latency (L2, probe 0.2, 10 runs, update running, 0 hot lines forced through `/debug/cache-lines`):** worst 557 ms, median 557 ms from the start of the collecting store to the stored Off; 527 ms with the 24 lines on the same tree. L2 cannot price an uncached store on silicon: the classic chip measured 3,287 ms uncached at rest (L3, `m1-config` D6), under the 5000 ms bound; task 9.4 checks it during an update.
- **Off bound with proof:** the low-heap bound of `config` (5000 ms), used only when the store actually has fewer than 24 lines.
- **The restart becomes patient once the update is switched** (`RestartKind::Unattended`, A30) for every update: under the full reserve it costs nothing. The restart task turns patient as soon as it sees `SLOTS.is_switched()`, at its wake or at any later check, so an installer restart that lands after the switch also waits for the Off store (never less safe). It does not take a `config::wifi::UnattendedRestart`: there is no separate request entry: the restart task takes its kind from `SLOTS.is_switched()` at its wake, at each check of the wait and after the log flush (`api::reset::restart_kind`, `SettleWait::patient_once_switched`), so the switch's own plain `restart::request()` and an installer restart after the switch are both patient (review 0.5; built in task 4.3).
- **Decision rule (probe 0.2, L2, applied 2026-12-19):** keep the relaxation only if an Off behind a collecting store during a held update with the cache starved is stored within 2000 ms at worst at L2. **Measured worst 557 ms in 10 runs: group 4 is kept** (owner Q2 accepted the same day). Since the archived 589 ms / 1,041 ms did not reproduce, the margin to 2000 ms is no evidence about silicon; the classic chip's uncached figure (3,287 ms, L3) stays under the 5000 ms bound, the patient restart covers it, and task 9.4 measures it.
- **L2 results (task 6.7 and 6.8, 2026-12-20, esp-emu esp32s3, aged map, 12 runs per row, same seeds).**
  - Held rows on the chain unit: 2 streams + a held upload running: free 53,944 B (63,888 B before); 3 streams: 48,408 B (58,352 B before); 3 streams + an upload with the link cut: 503 `busy`, streams kept.
  - R7, 2 streams + upload + 4 extra sequential requests during a collecting store: this change 12 of 12 admitted, lowest `min_free` 35,064 B, 0 runs under 32,768 B. `main`: 503 `busy` for all 12 uploads (the full need does not fit beside 2 streams and the upload's own connection), so it never runs the scenario. With 1 stream: `main` lowest 38,156 B (11 admitted, 1 busy), this change 38,040 B (12 admitted), 0 under the floor for both. **The decision rule is not triggered**; the 30,756 B dip of probe 0.2 did not reproduce in 24 runs of this change.
  - Off behind a collecting store, held update, cache starved (`/debug/cache-lines` 0): 10 runs, worst 557 ms, median 556 ms (bound 5000 ms), `min_free` ≥ 54,160 B.
- **Separable:** groups 1–3 do not depend on group 4.

**Rejected:**
- Keep the reserve. Then 2 streams + MQTT + upload depends on MQTT fitting in 2,223 B, or on `m2-ap-heap-on-demand`, or on the MQTT yield.
- Relax unconditionally. With the link down the controller may be charging, and an ESP32-only reset could then lose an Off while the charge continues.

### D8. Restart cases: what the controller is left in

| Case | Controller after | Nova after | Re-asserted at boot |
|---|---|---|---|
| Switch restart, held by a Nova gate only, button owned | asleep (0xFE), pilot +12 V (A19) | note → Nova's pause | `$FE` after the minimum off time (30 s from start) and the dwell, about 30–35 s after boot |
| Switch restart, user paused or Off during the upload | asleep | no note → external stop (user pause) or mode Off (stored, A15/D7) | Off: `$FS` first frame (existing). External: nothing until a resume |
| Switch restart, link down or status unknown | asleep, or whatever it was | no note → external stop if asleep, otherwise normal resync | existing |
| Switch restart, button not owned, or the restart gave up with a command unpublished or still queued (review 0.6) | asleep | no note → external stop | nothing until a resume |
| Switch of a foreign-confirmed upload | whatever it was (no hold) | zeros written. A later Nova image finds no note | existing |
| Older Nova image switched to, then back to this change with no power cycle | as left by the older image | the note names the first switch's sequence → `stale` → external stop (review 0.6) | nothing until a resume |
| Panic, watchdog or brownout of the ESP32 mid-upload | asleep if the hold had acted | no note → external stop | nothing until a resume (Q1) |
| Power cut of the unit | fresh boot (0x00 under the boot lock, or A) | normal start, note zeroed | existing boot-lock rule (minimum off time, then `$SB`) |
| Controller reboot mid-upload | wakes (0x00/A/B) | hold still in force | `RebootResend` `$FS` after `$AB` |

### D9. Coordination with `m2-mqtt-client` and `m2-ap-heap-on-demand`

**State of `m2-mqtt-client` (review 0.5, A23).** Its D2 is decided: the owner chose rule 3, so **every** upload ends the MQTT session. The original motive of group 4 ("2 streams + MQTT + upload") is gone: with the yield, the upload never shares the heap with a session. What the held reserve still buys is margin for the owner requirement "an upload beside 2 streams": 14,511 B instead of 2,223 B, where the full reserve once gave a 503 with one request in flight (D7). It also makes 3 streams + upload possible, though not promised. Group 4 is kept for that (owner Q2). Either change can land first, and neither blocks the other.

**Order of the two in the upload (one place, D3 step 5):** charging re-check and hold raise (steps 3–4, synchronous), then the proof wait (≤ 3000 ms), then the MQTT yield (≤ 500 ms), then `Block::take`. So:
- a 409 `charge_in_progress` after the PIN comes before the yield and never touches MQTT (its I11);
- a 503 at the yield or at `Block::take` drops both tokens, the hold and the MQTT resume, in the same `Upload` drop;
- worst case, 3.5 s pass between the PIN and the body reader's creation. The reader's bounds start at its creation (A10), so nothing else changes.

**Shared carrier.** The MQTT resume token and the `HoldToken` have the same lifetime: they are created after the PIN, dropped on every exit before the switch, and kept from the switch to the restart. Both ride in `api::firmware_update::Upload`. Whichever change lands second reuses the first one's slot in `Upload` and `Switching` rather than adding a second mechanism.

**What `m2-mqtt-client` may assume of this change:**
- The upload admission has two reserve figures, held (proven) and full. Its heap rows are measured with the hold proven (simulator in state A or B, link up) and again with the link cut (full reserve). Task 6.7 here, its task 6.5 there; the change that lands last re-runs both.
- HA sees the hold through the local API stream (`closed_gates`) whatever MQTT does.
- Over MQTT the session is aborted (RST) after the hold took effect, so the broker publishes the will `offline` at once (its A28, L2 unverified). The retained `<base>/status` may predate the hold (5 s rate limit). With availability `offline` that is acceptable, and no change is asked of `m2-mqtt-client`. The earlier recommendation of this design (publish before a DISCONNECT) is withdrawn, since the yield sends no DISCONNECT.

**What this change assumes of `m2-mqtt-client`:**
- MQTT memory is taken outside the upload admission. It only lowers `free`, and its admission folds the session's bytes back into the early check (its A30, `http/upload.rs`).
- MQTT never acts on charging. Future MQTT commands (M3) go through `Slots` (its D9) and meet the gate.

**`m2-ap-heap-on-demand`:** independent of the gate. Its "recovery reserve above the floor" applies to `try_buffer`, which `Block::take` uses. Whichever of the two lands last re-runs the ladder (task 6.7). The relaxation does not change the HTTP floor or that reserve.

### D10. Code placement (crates)

- **`evse-core`** (no_std): `Gate::FirmwareUpdate`, `Charger::hold_for_update`, `ChargerState::update_hold`, `StartHint` given with the creation time (`with_start_hint(hint, now_ms)`) and the first-observation rule in `run_state`, `charge_in_progress(&ChargerState, now_ms, max_age_ms) -> bool`, and `console_limits` filling `update_hold`. All L1.
- **`rapi`** (no_std): `ConsoleLimits.update_hold`, `ConsoleRefused::FirmwareUpdate`, and the refusal of `$FE`, `$FD`, `$FR` in `console_check` (D2). L1.
- **`api`**:
  - `charge_in_progress` in `admission` and as a re-check function;
  - `ApiError::ChargeInProgress`;
  - `Slots::update_hold` and the `HoldToken` that sets it and clears it by compare-exchange, owned by `Upload` (A27);
  - `Slots::handover_seq`, `enter_switched(seq)` recording it only for an `Upload` with a `HoldToken`, and the one-section view `{handover_seq, runs_published, no slot Open}` (D5);
  - `Heap` with both reserves and `proof(&ChargerState, number)`;
  - the note decision `handover_note(&Snapshot, now_ms, view) -> Option<u32>` (D5 write rules 1–5), the words `note_words(seq) -> [u32; 3]` and `note_valid(words, own_seq: Option<u32>) -> bool` (D5 read);
  - the console refusal reason `firmware_update` (`api::console::Refusal`);
  - gate name;
  - `api/openapi.yaml`: gate enum, the upload's error code and the console reason `firmware_update`, additive, `api_version` unchanged.
- **Firmware:**
  - `control.rs` feeding the hold from `SLOTS.update_hold()` before every input call and command run;
  - `upload.rs` steps 3–5 (number taken before `Block::take`, `CORE1_WAKE`, `STATUS_REQ` in the proof wait);
  - `ota.rs` `start`: the reserve chosen at `Block::take`, not the constant;
  - `restart.rs` note write on both reset paths and the patient restart once switched, with its own entry (A30);
  - `validity.rs` `self_mark_at_boot` returning the own entry's sequence, carried in `storage::Storage` (A33);
  - `main.rs` note read and clear between `storage::boot` and `control::build`, start hint with the creation time;
  - `ota.rs` `begin_switch` passing the `SwitchEntry` sequence to `Upload::switch` (A32);
  - `ota.rs`: final check also for the foreign flag.
- **`web-ui`:** locales, and the refusal text on the firmware page.

## Failure modes

### Steps that act × fault class

Steps:
- S2: raise the hold (`Slots` field write under its critical section, then `CORE1_WAKE`);
- S3: the gate closes on core 1 and `$FS` goes out;
- S4: the proof wait (`STATUS_REQ`, snapshot polls) and the reserve choice at `Block::take` (review 0.6);
- S5: body and flash (unchanged, `m1-ota`);
- S6: the switch (unchanged);
- S7: the restart's wait, the note write and the reset;
- S8: the release (cell cleared, gate open, Nova's `$FE` after the dwell);
- S9: the boot (note read and cleared, hint, first reading).

| Step | Error | Power cut | Restart request | Concurrent request | Client gone / cancelled | Stale or reordered input |
|---|---|---|---|---|---|---|
| S2 | Cannot fail (RAM write). Refused before it (409/503): token never created | Nothing kept: normal boot | Installer restart before the switch: reset, no note → external stop if asleep. Factory reset: the switch is refused 503 later (`enter_switched`), its restart writes no note → external stop, as after any factory reset today | Second upload: 409 `update_in_progress` before S2 (latch) | Dropped future drops the token: cell cleared | Check snapshot ≤ 1000 ms old, re-check and raise in one synchronous step: a charge starting in the window is held (D3) |
| S3 | `$FS` refused or times out: link retry and down rules. Status `unknown`, proof absent → full reserve | Controller and ESP32 reboot fresh; no note | As S2 | Resume → 409 `gate_closed`. Press → refused event. Off → applied. Pause → user pause (no note later) | Token drop reopens the gate. Nova resumes its own pause after the dwell | `$AT 03` trailing the `$FS` is attributed by existing D5 (paused by Nova). The proof needs a reading after the accepted `$FS` (A8) |
| S4 | No proof by 3000 ms (link down, `$FS` refused, no reading): full reserve. `Block::take` fails: 503 `busy`, token dropped, hold released (D3, 503 after the hold) | Nothing written; fresh boot, note zero | Installer restart before the switch: `handover_seq` 0 → zeros → external stop if asleep. Factory reset: as S2 | Off: applied at once (A14) and stored by the normal path, since no work block exists yet; the hold stays proven in mode Off (Nova's `$FS`, A29). Resume → 409 `gate_closed`. Second upload → 409 `update_in_progress` | Future dropped during the wait: the `Upload` and its token drop, hold released, no block taken | A reading received before `since_ms` (it may predate the `$FS`), a snapshot that echoes another upload's number, or no echo yet never proves: full reserve (I8). The proof uses only a snapshot that echoes this upload's hold, so it is newer than the raise |
| S5 | `storage_error` / 422 / 400: latch and token dropped together. Gate opens, `$FE` after the dwell | Running slot boots; controller fresh | Reset; no note → external stop | Off: served before the next flash call, bound per D7 | Same as error | — |
| S6 | Restored → latch Idle, token dropped (S8). Unrestored → restart at once (S7) | Previous image boots (unchanged D7); no note → external stop if the controller kept power | Waits until the read-back (unchanged). An installer restart after the switch is the restart after a switch: patient, and it writes the note by the D5 rule | Factory reset refused 503 from Switched (unchanged) | Config task owns the outcome; hold kept to the reset | — |
| S7 | Note write cannot fail (RAM). Store still failing at 60 s: reset anyway (unchanged `settings_not_saved`); the note then follows rules 1–5 on both reset paths, and an unpublished or still-queued command gives zeros (D5 rule 2, review 0.6) | Before the reset: as S6. After: the note is zeroed by esp-hal at power-on | — | A command queued and not applied, or applied and not published, at the last check: zeros → external stop (rule 2). No command can be queued after the check: handlers run on this core's executor, with no `.await` before the reset (A34). What remains is a controller-side change after the check (its delay timer, D5 residual) | Restart requested whatever the client does (unchanged) | Note from the last-check snapshot only, read after the `Slots` view, and only if that snapshot is ≤ `SNAPSHOT_MAX_AGE_MS` old (stalled core 1 → zeros). A foreign-confirmed switch has `handover_seq` 0 → zeros |
| S8 | Link down at release: nothing sent. Nova's pause survives the link cut and resumes after resync and dwell | Fresh boot | Reset before `$FE`: no note → external stop | Second upload right after: new hold, new number; resume rules restart | — | Gate flapping: at most one `$FS`, no `$FE` within the dwell (existing) |
| S9 | Invalid note (zeros, garbage, bad check, or a sequence other than this boot's own entry's): no hint → external stop (today's rule). `otadata` unreadable at boot: no own sequence → no hint | Power-on zeroes the note | Panic before the read and before the self-mark: the same entry boots again and the note is still valid; no frame reached the controller, since the UART does not exist yet (A33). Panic after the self-mark: the previous image boots, `stale`. Panic after the read: note already cleared → external stop | First reading not 0xFE, a first 0xFE received while the link is down (A37), or a controller reboot first: hint discarded | — | Hint used only on the **first** observation after start, and only within `HANDOVER_MAX_MS` of the `Charger`'s creation (link down at boot → external stop). A note left by an earlier switch (downgrade and back) names an older sequence: `stale` (review 0.6) |

### Events of the brief

| Event | Resulting state | Why safe |
|---|---|---|
| Client gone or aborts mid-body | Latch and hold released, `otadata` unchanged. Nova resumes its own pause after the dwell, the minimum off time from the `$FS`, and fresh gates | Release by drop (D4). Resume only by existing rules (A3) |
| Image validation failure (422) | Same as above | Same |
| Flash write, erase or read-back error (503 `storage_error`) | Same. Switch failure follows the restore rules of `m1-ota` D7 | Same |
| Upload stall (10 s idle) or 300 s bound | Same, 400 `invalid_body` | Same. The hold is bounded by 400 s anyway |
| Comms loss before the pause is acknowledged | The gate is closed; `$FS` goes out after the resync. Proof absent → full reserve. Upload continues | Nothing can raise current (comms-loss cap 6 A). The controller may charge until the resync, as today |
| Comms loss while held | Controller stays asleep (A19, A20 probe). Upload continues. A restart with status unknown writes no note → external stop | Sleep is controller state, so link loss does not wake it. Conservative after the restart |
| Comms loss at release | Gate open; no `$FE` until resync and dwell | Pause ownership survives a link cut (existing) |
| Planned restart at the end | D8 rows 1–3 | Note only for a Nova gate pause; otherwise today's external stop |
| Unplanned reset or brownout mid-upload | Controller asleep if held. No note → external stop. If both lost power: fresh boot | Fails to the stopped side (Q1) |
| Concurrent second upload | 409 `update_in_progress`, first continues, hold unchanged | Latch (unchanged) |
| Concurrent "start" (resume command, short press, Off→Normal, future schedule or energy manager) | Refused (`gate_closed`, refused event), Off→Normal ends only a user pause. Future sources are caps or gates, AND-ed | Gates are AND-ed; no source reopens one |
| Vehicle plugged in mid-upload | Controller asleep from S3: pilot +12 V, no PWM, so no charge. EV flag set. After a successful update the hand-over resumes. After a failed one, Nova's resume after the dwell | A19. The vehicle never sees PWM |
| Controller reboots mid-upload | Wakes in 0x00/A/B; `$FS` re-sent after `$AB`. Without the boot lock a vehicle in B could close the relay for at most one exchange | Existing reboot handling. Residual bounded by one RAPI exchange (≤ 2000 ms) |
| Hold never dropped (bug) | Gate reopens 400 s after core 1 first saw the number | D4 bound |
| Factory reset during the hold (before the switch) | The reset pauses (already asleep), erases, restarts. The upload's switch, if it comes, is refused 503 `busy`. No note | As today after a factory reset: external stop, the user resumes |
| 503 `busy` after the hold was raised (yield, `Block::take`, `ota::start`) | Hold released. One `$FS`, then Nova's `$FE` after the dwell and the minimum off time | A pause cycle for nothing (D3), never a start |
| Controller fault during the hold that clears itself (e.g. GFCI retry) | No `$FS` to a fault state (A2). Once it clears, the controller returns to A/B/C on its own, and `$FS` goes at the first active reading | Same exposure as a controller reboot: at most one exchange |
| Button press during the restart window | Button owned: `$AN` only, unanswered, the controller stays asleep (A20). Not owned: no note was written (D5 rule 5) → external stop | No note without `button_owned`; and the hint is discarded if the first reading shows the controller awake |
| Link down at the new image's boot for longer than `HANDOVER_MAX_MS` | Hint discarded. A later sleeping reading is an external stop | Conservative (D5) |
| Downgrade to an older Nova image under the hold, user pause later, OTA back with no power cycle (review 0.6) | The older image never clears the note. The new image's own entry has a higher sequence: `stale`, external stop, no `$FE` | The note names its switch (D5 format) |
| Restart that gives up at its bound with a command just applied and not published, or still queued | Zeros, external stop | D5 rule 2 on both reset paths |
| Debug console `$FE`, `$FD` or `$FR` during the hold | 409 `command_refused` reason `firmware_update`, at submit or at the pick; nothing written | D2 "Debug console" |
| Crash (panic) during a held upload | No note (this boot cleared it at its start; a panic writes none) → external stop at the next boot | Fails to the stopped side (Q1) |

### Invariants (each has a test task)

- **I1.** After core 1 has applied an update hold, and while that hold is within its bound, no `$FE` and no `$SB` that ends a pause is taken from the link, the debug console's included: a console `$FE`, `$FD` or `$FR` is refused at submit and at the pick (review 0.6). [L1 proptest 1.4 and 1.7, L2 6.3]
- **I2.** An upload is answered 409 `charge_in_progress` if and only if a snapshot within its maximum age shows status `charging` at admission or at the check after the PIN. An older snapshot or a link not up never refuses. [L1 2.1]
- **I3.** Every end of an upload before the switch clears `Slots::update_hold` in the same step that releases the update latch. A `HoldToken`'s drop clears the cell only if it still holds that token's own upload number (compare-exchange in the critical section), so a late drop never clears a newer upload's hold (review 0.6). [L1 2.2, L2 6.4]
- **I4.** A hold number first seen more than 400,000 ms ago no longer closes the gate. [L1 1.2]
- **I5.** Releasing the hold never sends `$FE` before the resume dwell has passed since every gate reopened, nor within the minimum off time. It never ends a user pause, an external stop or mode Off. [L1 1.3]
- **I6.** The restart's last check writes the note, on either reset path, only if the `Slots` view read before its snapshot shows a switch by a held Nova upload (`handover_seq != 0`), every applied command published and no command queued, and that snapshot is no older than `SNAPSHOT_MAX_AGE_MS` and shows the link up and paused by Nova for a gate with `button_owned` and `pause_confirmed_at_ms` set (D5 rule 6). Otherwise it writes three zeros. A foreign-confirmed switch always gives zeros. [L1 2.3, L2 6.6 and 6.10, L3 0.1b and 9.3]
- **I7.** A new image treats a first sleeping reading as Nova's pause only with a valid note, only if that reading is received with the link up, and only if it comes within `HANDOVER_MAX_MS` of the `Charger`'s creation. It clears the note before its charger and its RAPI UART exist. A controller reboot, a first reading that is not sleeping, or a first 0xFE received while the link is down discards the hint. [L1 1.5 and proptest 1.4]
- **I8.** The held reserve is used only on a snapshot that echoes this upload's hold with `pause_confirmed_at_ms ≥ since_ms`. Otherwise the full reserve applies. [L1 4.1]
- **I9.** The hold never raises the permitted current and never reopens another gate. [L1 proptest 1.4]
- **I10.** During a held update the relay log shows only commands of the existing control set, and none of `$SC n M`, `$FF <safety> 0`, `$Z0`, `$FF E`, `$FC`. [L2 6.3]
- **I11.** An upload admitted at `Block::take` with the held reserve is checked at `ota::start` against the same reserve, and an unproven one against the full reserve. [L1 4.1 and 4.2, L2 6.5]
- **I12.** Once the update is switched, every restart waits as an unattended restart, whoever requested it. [L1 4.3, L2 6.8]
- **I13.** A note is accepted only by a boot whose own `otadata` entry has the sequence the note names. A note written for an earlier switch is never accepted after a later switch, whatever image made it. [L1 2.3, L2 6.6 `test_scenario_stale_note_after_a_downgrade`]

## Risks / Trade-offs

- **R1. RTC retention under upstream bootloaders (A18).** Resolved by probes 0.1 and 0.1b (L2, and L3 on the 4 MB board and the test charger). The fallback stays on record in case a later bootloader loses the words: rtc_fast on the PRO CPU first; otherwise the external stop after every update, which needs an owner decision.
- **R2. Every Nova update now stops the controller** for the upload plus about 35 s after the restart, even with no vehicle. This is visible as "paused (firmware update)". It is the price of the guarantee (D2).
- **R3. Hand-over residual** (D5): a wake and a new sleep inside the restart window (1–5 s expected, at most `HANDOVER_MAX_MS`) are resumed. The note now needs `button_owned` (D5 rule 5, review 0.6), so presses cannot do that, and only the controller's delay timer can (A20). Accepted by gate 0.6. The cost of rule 5, an external stop after every update on a controller whose button Nova does not own, is recorded in D5 with its revisit condition.
- **R4. Off persistence under the held reserve** (D7): up to the 5000 ms low-heap bound for a full power cut during an upload, gated by probe 0.2.
- **R5. L2 fidelity (probes 0.1, 0.3):** esp-emu keeps RTC memory across the guest's resets, so the hand-over is L2. The simulator does not flag a vehicle plugged in while asleep (no 0x0100), keeps its sleep across `$FR` and models no button or timer wake: those checks are L3 (9.7, 9.9, and the controller-reboot rows of the failure table). A scenario may not rely on the simulator's frozen vflags while asleep.
- **R7. `min_free` under traffic during a collecting store (probe 0.2, L2).** With 4 extra sequential requests during a store, one run in six dipped to 30,756 B, 2,012 B under the 32,768 B floor. **Disposition (review 0.5): accept, with a baseline on main** (task 6.7). **Baseline measured 2026-12-20 (L2): rule not triggered, see D7.**
  - **Why accept.** By code, the read cache takes a hot line only while `free − line ≥ CACHE_HOT_RESERVE` (floor + `CACHE_HTTP_HEADROOM`), whatever the upload reserve (`storage.rs:237-291`). So in both regimes the cache stops at the same point, and the held reserve changes how often a store runs near that point, not how deep it goes. The headroom is sized for an upgrade and an Off, or two plain requests. "Three or more fresh connections at once" is the residual that `storage.rs:241-245` already documents, which probe 0.2's traffic hit. HTTP buffers are floor-gated (`try_buffer`), but the radio, the network stacks and core 1 allocate from the same heap without that check, so "the floor is approximate by their size" (`firmware/esp32/src/http.rs:300-313`). Which allocation crossed the floor is **unverified**. The floor is a margin, not an allocator limit: no reset was seen.
  - **Why it is safe under the hold.** Suppose the dip ever ended in an allocation failure, which resets the unit (`http.rs:304-306`). During a proven hold the controller is asleep, the reset writes no note, and the new boot latches an external stop. An Off store cut that way leaves no charge either. Only a full power cut is exposed, which owner Q2 accepted.
  - **Rejected:**
    - bound the cache's admission by the upload state: it slows the Off store and touches `m1-config` D7's tuning for a residual that predates this change;
    - raise `HEAP_RESERVE_HELD_BYTES`: it does not move the cache's stop point.
  - **Baseline decision rule** (strengthened by review 0.6). Task 6.7 runs the probe's traffic method on main and on this change (full reserve on main, held on this change; 2 streams + upload + 4 extra requests during a store; 12 runs each). Group 4 stops until the architect and the owner decide if **any** of these holds:
    - main never dips under the floor while this change does;
    - this change has 3 or more runs under the floor than main in its 12;
    - this change's lowest `min_free` is more than 1,024 B below main's.

    Otherwise the residual is `m1-config`'s, and it is recorded there when main also dips.
- **R6. Flash:** estimated under +3 KB on `release esp32`; **measured 2026-12-20 (task 3.6, L1): +6,240 B** on `release esp32` (1,134,704 → 1,140,944 B, headroom 31,920 B) and +6,800 B on `test esp32s3` (1,189,824 → 1,196,624 B), against `main` 0b89ac66, groups 1 to 4 included. Headroom is 38,160 B on main (`m2-mqtt-client` A7). If `m2-mqtt-client` lands first (`minimq` +28,896 B, its A19), **about 3 KB** is left on `release esp32` (31,920 − 28,896 = 3,024 B): not a comfortable margin, and the size gate is the first thing to revisit then (the change that lands second must find its own bytes).

## Design review 0.5 (2026-12-19, fresh architect)

Findings folded above, each marked "review 0.5" where it is used:
- the third heap check, `ota::start`, gets the chosen reserve (A10, D3, I11);
- the hold cell lives in `api::queue::Slots`, not in `shared.rs`, so the `api` token can clear it; raising it wakes core 1 (A27, D2);
- the proof asks for one reading, so that a controller Nova had already paused is proven too (A29, D7);
- the note and the patient restart key on "switched", which covers an installer restart after the switch; the note also needs a fresh snapshot (A30, D5, D7, I6, I12);
- the hand-over hint expires 15 s after start (D5, I7, A31 unverified);
- the button ownership kept in the controller's EEPROM narrows R3; the boot lock is released only by `$SB` (A20);
- D9 is rewritten against the decided `m2-mqtt-client` (rule 3 for every upload, abort without DISCONNECT);
- D4 budget re-derived from the picoserve deadline (A10);
- new failure rows: factory reset during the hold, 503 after the hold, a fault that clears itself, a press during the restart, a link down at boot, a panic before the note is read;
- R7 disposition: accept, with a baseline on main;
- a duplicate requirement was cut ("The update hold is bounded" in `firmware-update` duplicated `charge-control`).

## Safety review 0.6 (2026-12-19, `safety-reviewer`): verdict FIX, folded

Findings 1–8 are folded above, each marked "review 0.6" where it is used:
1. (HIGH) A stale note could resume a user pause or an external stop after a downgrade and an OTA back. The note now names the `otadata` sequence of its switch, `[NOTE_MAGIC, seq, !(NOTE_MAGIC ^ seq)]`, and is accepted only by a boot from that entry. A switch with no hold (foreign-confirmed) writes zeros (A32, A33, D5 format/write/read, I13, tasks 2.2, 2.3, 3.4, 3.5, 3.7, 6.6).
2. (MEDIUM) The restart's give-up path skipped condition (4). The note now also needs `runs_published` and no queued command, read before the snapshot, on both reset paths (A34, D5 rule 2, S7, I6, tasks 2.3, 3.4).
3. `button_owned` adopted as D5 rule 5, with its cost and revisit condition (A36, D5 residual, R3).
4. The `HANDOVER_MAX_MS` clock starts at the `Charger`'s creation. The note is read before the RAPI UART exists, and a first 0xFE seen while the link is down discards the hint (A33, A37, D5, I7, task 1.5).
5. Debug console `$FE`, `$FD` and `$FR` are refused during the hold: 409 `command_refused` reason `firmware_update` (A35, D2, I1, task 1.7, debug-console delta).
6. The R7 baseline rule is strengthened (R7, task 6.7).
7. New L2 crash test, proptest 1.4 extended to I7, and failure rows for S4, the proof wait and the reserve choice (tasks 1.4, 6.12).
8. `HoldToken::drop` clears the cell by compare-exchange (I3, task 2.2).

## Open Questions (owner)

All three answered by the owner on 2026-12-19 (task 0.4). No design change was needed: each answer accepts the recommended option.


- **Q1.** After an unplanned reset during an upload (crash, watchdog, ESP32 brownout), the controller stays asleep and the new boot reports an external stop: the user must resume. Recommended (conservative). The alternative is a note refreshed from every snapshot, which also resumes after a crash. Its residual: a user pause in the last 0.5 s before the crash is resumed. Do you accept the conservative choice? **Answer (2026-12-19): yes.** No hand-over after an unplanned reset.
- **Q2.** Under a proven hold, an Off made during an upload may be stored with the low-heap latency: at most 5000 ms, about 1 s measured at L2 and about 3.3 s at worst on the classic chip. Its only exposure is a full power cut in that window. This frees about 12 KB, so the upload fits beside 3 streams or 2 streams + MQTT. Do you accept the relaxation (D7)? **Answer (2026-12-19): yes.** Group 4 still depends on probe 0.2's decision rule.
- **Q3.** A vehicle connected but not charging (state B) is accepted and held during the upload. Its charge resumes about 35 s after the restart. Do you confirm, rather than refusing it like a charge? **Answer (2026-12-19): yes.** State B is accepted and held.
