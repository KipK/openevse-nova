# Design: m2-ota-not-while-charging

## Context

See proposal.md. Owner idea of 2026-12-19:
1. refuse a Wi-Fi module firmware upload while a charge is in progress, since the upload ends in a restart;
2. hold a Nova-owned pause for the whole upload, through the single RAPI owner, released on failure or abort;
3. evaluate relaxing the upload heap reserve now that no charge can run during an upload.

This reverses `m1-ota` D5 owner answer Q1 ("Nova image in any charging state") for charges in progress. `m1-ota` D5 option B ("refuse every update while charging") was rejected then for blocking updates during long sessions. The owner now accepts that cost.

Verification levels: L1 host, L2 esp-emu esp32s3 with the relay and OpenEVSE_Emulator, L3 hardware (owner only). "Unverified" marks a claim that a group-0 probe settles before implementation.

Safety-relevant: RAPI pause and resume, persistence of Off, restart, comms loss. Flagged for `safety-reviewer` (tasks 0.6 and 8.3).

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
| A18 | **Probe 0.1 (2026-12-19), L1/L2; bootloader retention still unverified (probe 0.1b, L3).** esp-hal 1.3.0 places a `#[ram(unstable(rtc_slow, persistent))]` static in `.rtc_slow.persistent`, first in RTC slow memory: `0x50000000` on esp32 and esp32s3, `.rtc_slow.text/data/bss` empty. A non-`mut` `portable_atomic::AtomicU32` compiles with no `unsafe` in Nova's source (esp-hal implements `Persistable` only for `portable_atomic`'s atomics and arrays of them, so `firmware/esp32` adds the already-locked `portable-atomic =1.15.0`). `cargo test -p rapi --test unsafe_policy` passes, but it scans host members only, not `firmware/esp32`. The address was identical in eight builds (esp32 and esp32s3, two version suffixes, `force-single-core` on and off). Each persistent static is its own input section, so the order of two statics is the linker's: the address is stable only while the note is the **only** persistent static of the image (one `[AtomicU32; 2]`), which `build.sh` checks (symbol at `_rtc_slow_persistent_start`, task 3.6). **esp-emu keeps the words** across the guest's `software_reset()` (installer restart) and across an OTA switch restart (image A writes, image B, another build, reads), and read-and-clear leaves zero for the next boot (L2, esp32s3; the classic chip is `nm` only). **Hardware (probe 0.1b, partial, L3, 2026-12-19):** the words survive the installer restart and the OTA switch restart on the 4 MB v1.0 board under the upstream 4 MB bootloader and on the test charger (16 MB, bootloader left by upstream v6.0.0). The first boot after an older image read random words, which the magic + complement check rejects. After an owner power cycle of the armed 4 MB board the words read zero (`reset_reason` 1). The 16 MB v3.0 dev board (IDF 5.5.5) is not run: owner decision, same behaviour | probe 0.1, branch `probe/m2-ota-not-while-charging` 6679c65c (`tests/l2/probe_0_1_rtc.py`); `esp-hal-1.3.0/src/lib.rs:649-666`, `soc/mod.rs:228-233`; probe 0.1b |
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
| A31 | Time from a Nova boot to its first state observation (resync) is about 1–5 s (design estimate, **unverified**; task 6.6 records it at L2 and 9.1 at L3). The hint bound of D5 (15000 ms) rests on it | to be measured |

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
  - a pending resume decision is cancelled (A3, A4).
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
| A drop that never happens (bug, wedged `config` task) | Core 1 stops honouring a number it first saw more than `HOLD_MAX_MS` = 400,000 ms ago. Budget of a slow but healthy upload, from the raise: proof wait 3 s, MQTT yield 0.5 s, body 300 s (one deadline from the reader's creation, A10), then the last sector and the switch. Those are not under the reader's deadline and each flash call may wait for a due store: estimated ≤ 10 s, **unverified**, recorded by task 6.4. Then the restart request 3 s and the patient restart wait ≤ 60 s (D7): about 377 s in all, 23 s under the bound | L1 |
| Bound expires after the switch, before the reset (only if the budget above is overrun) | The gate reopens. Nova's own pause still needs the dwell (30 s), so the reset normally comes first. The note follows the D5 rule on the snapshot of the last check: `Nova(Gate)` while the dwell runs gives a note, and a resume under way gives none, hence an external stop | L1 (1.2) |
| Network core hung | Supervision restarts within 5 s (A25). RAM is lost, so the hold is gone | existing |
| Any reset | The cell is RAM: gone. The controller may still sleep. Without a note that is an external stop (A7) | L2, L3 |

### D5. Hand-over across the restart (the note)

**Problem.** A successful update restarts while the hold keeps the controller asleep (A19). A fresh Nova latches a sleeping controller as an external stop (A7). Without a hand-over, **every** update would leave the charger asleep until the user resumes, even with no vehicle.

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. Note in RTC slow memory, written on the switch's restart, read and cleared at boot (chosen)** | One persistent static (2 words), one decision function (L1), a start hint in the `Charger` | Retention unverified under the upstream bootloaders (probe 0.1). A lost note fails safe: external stop | Nothing |
| B. Release before the restart: open the gate, wait for Nova's `$FE`, then restart | No new memory | The restart waits ≥ 30 s (dwell). With a vehicle it restarts into the charge just resumed, which defeats the purpose | — |
| C. Refuse the switch when the hold stopped a vehicle (no memory) | Small | The upload is wasted, and the vehicle waits out the dwell. Worse than no hold at all, where the vehicle keeps charging and only the final check refuses | — |
| D. Note in `nvs` | No new memory kind | A flash write on the restart path, and a record kind older images do not know: they would treat the record as unreadable and not mark themselves (A11 of `m2-mqtt-client`) | Record-kind budget |

**Rules of A.**
- **Format.** One `[portable_atomic::AtomicU32; 2]` in `#[ram(unstable(rtc_slow, persistent))]`, the only persistent static of the image (A18): `NOTE_MAGIC` and its bitwise complement. Valid only if both match. RTC slow memory is used, not fast, because the classic ESP32's RTC fast memory belongs to the PRO CPU only; this is from the TRM and confirmed by probe 0.1.
- **Write.** Only on a restart whose last check finds the update switched (`SLOTS.is_switched()`, A27). That is the switch's own restart (`Restart::for_switch`), and also an installer restart that lands between the switch and it (A30): both boot the new image with the hold still in force. A restart before the switch, a factory reset's included, writes zeros. The write runs in the restart's last check after the log flush, with no `.await` before the reset (A16), from the snapshot that check uses. That snapshot holds every command core 1 applied (restart condition 4). It must also be at most `SNAPSHOT_MAX_AGE_MS` old at the check (A28), otherwise zeros (review 0.5: a stalled core 1 must not hand over a stale view). The note is written when that snapshot shows `status == paused` with `paused_by == Nova(Gate)`. That excludes mode Off, a user pause, an external stop and an unknown state, by the precedence of `paused_by` (`mod.rs:1042-1074`). Otherwise both words are written 0. Any Nova gate pause qualifies, not only `firmware_update`: it is Nova's own pause either way, and the new image re-closes its own gates (the heartbeat gate is closed at boot until verified).
- **Read.** In `main`, before the `Charger` is built, the note is read, then both words are written 0. A valid note gives `StartHint::UpdateHandover`. Power-on is zeroed by esp-hal (A17). A brownout or a watchdog leaves at most the previous boot's note, which that boot cleared at its start if it got that far. A new image that resets **before** it reads the note (a panic in early init) leaves the note for its next boot. That is still correct: no Nova frame reached the controller in between, so its sleep is still the update's.
- **Effect in the charger.** On the **first** state observation after start, if it shows 0xFE and the hint is present, no external stop is latched. Nova's own gate pause is set instead (`nova_paused`), with cause gate. `$FE` follows by the existing rules: not before the minimum off time from Nova's start (30 s) and not before every gate (the heartbeat included) has stayed open for the dwell. The hint is discarded by any of:
  - a first observation of anything else;
  - a controller reboot seen or detected before it;
  - **no first observation within `HANDOVER_MAX_MS` = 15000 ms of Nova's start** (review 0.5). Without this bound, a link down at boot would keep the hint for hours, and a sleep the controller's delay timer made in the meantime would be resumed as Nova's. The value is about 3× the expected resync time (A31, unverified), and task 6.6 records the real one.
- **Unplanned resets** (panic, watchdog, brownout, power cut, an installer restart before the switch, a factory reset) write no note. A controller left asleep is an external stop: the user resumes. The owner accepted this conservative choice (Q1, 2026-12-19).
- **Older or foreign images** ignore the note, which gives an external stop.
- **Residual.** Between the last check and the new image's first reading (1–5 s expected, at most `HANDOVER_MAX_MS`), the controller is already asleep. While Nova owns the button (`$FF B 0`, kept in the controller's EEPROM, A20), a press only sends `$AN`, which nobody answers during the restart: it cannot wake the controller. What remains:
  - a wake followed by a new sleep by the controller's own delay timer inside the window;
  - with the button **not** owned (`button_owned` false: `$FF B 0` refused or not verified yet), two presses inside the window.

  Either would be resumed wrongly. A single wake is harmless: the reading then shows the controller active and the hint is discarded. Accepted and flagged to `safety-reviewer`, with one option for gate 0.6: write the note only when the snapshot also shows `button_owned`. That removes the press case, at the cost of an external stop after each update on a controller whose button Nova does not own.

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
- **The restart becomes patient once the update is switched** (`RestartKind::Unattended`, A30) for every update: under the full reserve it costs nothing. The restart task turns patient as soon as it sees `SLOTS.is_switched()`, at its wake or at any later check, so an installer restart that lands after the switch also waits for the Off store (never less safe). It does not take a `config::wifi::UnattendedRestart`: the glue gets a separate entry, for example `restart::request_after_switch(Restart)` consuming the `api` token (review 0.5).
- **Decision rule (probe 0.2, L2, applied 2026-12-19):** keep the relaxation only if an Off behind a collecting store during a held update with the cache starved is stored within 2000 ms at worst at L2. **Measured worst 557 ms in 10 runs: group 4 is kept** (owner Q2 accepted the same day). Since the archived 589 ms / 1,041 ms did not reproduce, the margin to 2000 ms is no evidence about silicon; the classic chip's uncached figure (3,287 ms, L3) stays under the 5000 ms bound, the patient restart covers it, and task 9.4 measures it.
- **Separable:** groups 1–3 do not depend on group 4.

**Rejected:**
- Keep the reserve. Then 2 streams + MQTT + upload depends on MQTT fitting in 2,223 B, or on `m2-ap-heap-on-demand`, or on the MQTT yield.
- Relax unconditionally. With the link down the controller may be charging, and an ESP32-only reset could then lose an Off while the charge continues.

### D8. Restart cases: what the controller is left in

| Case | Controller after | Nova after | Re-asserted at boot |
|---|---|---|---|
| Switch restart, held by a Nova gate only | asleep (0xFE), pilot +12 V (A19) | note → Nova's pause | `$FE` after the minimum off time (30 s from start) and the dwell, about 30–35 s after boot |
| Switch restart, user paused or Off during the upload | asleep | no note → external stop (user pause) or mode Off (stored, A15/D7) | Off: `$FS` first frame (existing). External: nothing until a resume |
| Switch restart, link down or status unknown | asleep, or whatever it was | no note → external stop if asleep, otherwise normal resync | existing |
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

- **`evse-core`** (no_std): `Gate::FirmwareUpdate`, `Charger::hold_for_update`, `ChargerState::update_hold`, `StartHint` and the first-observation rule in `run_state`, and `charge_in_progress(&ChargerState, now_ms, max_age_ms) -> bool`. All L1.
- **`api`**:
  - `charge_in_progress` in `admission` and as a re-check function;
  - `ApiError::ChargeInProgress`;
  - `Slots::update_hold` and the `HoldToken` that sets and clears it, owned by `Upload` (A27);
  - `Heap` with both reserves and `proof(&ChargerState, number)`;
  - the note decision `handover_note(&Snapshot, now_ms, switched: bool) -> bool` (paused by Nova for a gate, snapshot within `SNAPSHOT_MAX_AGE_MS`, update switched);
  - gate name;
  - `api/openapi.yaml`: gate enum and error code, additive, `api_version` unchanged.
- **Firmware:**
  - `control.rs` feeding the hold from `SLOTS.update_hold()` before every input call and command run;
  - `upload.rs` steps 3–5 (number taken before `Block::take`, `CORE1_WAKE`, `STATUS_REQ` in the proof wait);
  - `ota.rs` `start`: the reserve chosen at `Block::take`, not the constant;
  - `restart.rs` note write and the patient restart once switched, with its own entry (A30);
  - `main.rs` note read and clear, start hint;
  - `ota.rs`: final check also for the foreign flag.
- **`web-ui`:** locales, and the refusal text on the firmware page.

## Failure modes

### Steps that act × fault class

Steps:
- S2: raise the hold (`Slots` field write under its critical section, then `CORE1_WAKE`);
- S3: the gate closes on core 1 and `$FS` goes out;
- S5: body and flash (unchanged, `m1-ota`);
- S6: the switch (unchanged);
- S7: the restart's wait, the note write and the reset;
- S8: the release (cell cleared, gate open, Nova's `$FE` after the dwell);
- S9: the boot (note read and cleared, hint, first reading).

| Step | Error | Power cut | Restart request | Concurrent request | Client gone / cancelled | Stale or reordered input |
|---|---|---|---|---|---|---|
| S2 | Cannot fail (RAM write). Refused before it (409/503): token never created | Nothing kept: normal boot | Installer restart before the switch: reset, no note → external stop if asleep. Factory reset: the switch is refused 503 later (`enter_switched`), its restart writes no note → external stop, as after any factory reset today | Second upload: 409 `update_in_progress` before S2 (latch) | Dropped future drops the token: cell cleared | Check snapshot ≤ 1000 ms old, re-check and raise in one synchronous step: a charge starting in the window is held (D3) |
| S3 | `$FS` refused or times out: link retry and down rules. Status `unknown`, proof absent → full reserve | Controller and ESP32 reboot fresh; no note | As S2 | Resume → 409 `gate_closed`. Press → refused event. Off → applied. Pause → user pause (no note later) | Token drop reopens the gate. Nova resumes its own pause after the dwell | `$AT 03` trailing the `$FS` is attributed by existing D5 (paused by Nova). The proof needs a reading after the accepted `$FS` (A8) |
| S5 | `storage_error` / 422 / 400: latch and token dropped together. Gate opens, `$FE` after the dwell | Running slot boots; controller fresh | Reset; no note → external stop | Off: served before the next flash call, bound per D7 | Same as error | — |
| S6 | Restored → latch Idle, token dropped (S8). Unrestored → restart at once (S7) | Previous image boots (unchanged D7); no note → external stop if the controller kept power | Waits until the read-back (unchanged). An installer restart after the switch is the restart after a switch: patient, and it writes the note by the D5 rule | Factory reset refused 503 from Switched (unchanged) | Config task owns the outcome; hold kept to the reset | — |
| S7 | Note write cannot fail (RAM). Store still failing at 60 s: reset anyway (unchanged `settings_not_saved`) | Before the reset: as S6. After: the note is zeroed by esp-hal at power-on | — | Command applied after the last check is applied but never answered, as on a power cut. A user pause there is resumed by the new image (residual, D5) | Restart requested whatever the client does (unchanged) | Note from the last-check snapshot only, and only if that snapshot is ≤ `SNAPSHOT_MAX_AGE_MS` old (stalled core 1 → zeros) |
| S8 | Link down at release: nothing sent. Nova's pause survives the link cut and resumes after resync and dwell | Fresh boot | Reset before `$FE`: no note → external stop | Second upload right after: new hold, new number; resume rules restart | — | Gate flapping: at most one `$FS`, no `$FE` within the dwell (existing) |
| S9 | Invalid note: no hint → external stop (today's rule) | Power-on zeroes the note | Panic before the note is read: the next boot reads it, and no frame reached the controller in between (D5). Panic after it: note already cleared → external stop on the next boot | First reading not 0xFE, or a controller reboot first: hint discarded | — | Hint used only on the **first** observation after start, and only within `HANDOVER_MAX_MS` of start (link down at boot → external stop) |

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
| Button press during the restart window | Button owned: `$AN` only, unanswered, the controller stays asleep (A20). Not owned: residual R3 | Hint discarded if the first reading shows it awake |
| Link down at the new image's boot for longer than `HANDOVER_MAX_MS` | Hint discarded. A later sleeping reading is an external stop | Conservative (D5) |

### Invariants (each has a test task)

- **I1.** After core 1 has applied an update hold, and while that hold is within its bound, no `$FE` and no `$SB` that ends a pause is taken from the link. [L1 proptest 1.4, L2 6.3]
- **I2.** An upload is answered 409 `charge_in_progress` if and only if a snapshot within its maximum age shows status `charging` at admission or at the check after the PIN. An older snapshot or a link not up never refuses. [L1 2.1]
- **I3.** Every end of an upload before the switch clears `Slots::update_hold` in the same step that releases the update latch. [L1 2.2, L2 6.4]
- **I4.** A hold number first seen more than 400,000 ms ago no longer closes the gate. [L1 1.2]
- **I5.** Releasing the hold never sends `$FE` before the resume dwell has passed since every gate reopened, nor within the minimum off time. It never ends a user pause, an external stop or mode Off. [L1 1.3]
- **I6.** The note is valid after a reset only if that restart's last check found the update switched and used a snapshot no older than `SNAPSHOT_MAX_AGE_MS` that shows paused by Nova for a gate. [L1 2.3, L2 6.6, L3 0.1b and 9.3]
- **I7.** A new image treats a first sleeping reading as Nova's pause only with a valid note, and only if that reading comes within `HANDOVER_MAX_MS` of its start. It clears the note before its charger starts. A controller reboot or a first reading that is not sleeping discards the hint. [L1 1.5]
- **I8.** The held reserve is used only on a snapshot that echoes this upload's hold with `pause_confirmed_at_ms ≥ since_ms`. Otherwise the full reserve applies. [L1 4.1]
- **I9.** The hold never raises the permitted current and never reopens another gate. [L1 proptest 1.4]
- **I10.** During a held update the relay log shows only commands of the existing control set, and none of `$SC n M`, `$FF <safety> 0`, `$Z0`, `$FF E`, `$FC`. [L2 6.3]
- **I11.** An upload admitted at `Block::take` with the held reserve is checked at `ota::start` against the same reserve, and an unproven one against the full reserve. [L1 4.1 and 4.2, L2 6.5]
- **I12.** Once the update is switched, every restart waits as an unattended restart, whoever requested it. [L1 4.3, L2 6.8]

## Risks / Trade-offs

- **R1. RTC retention under upstream bootloaders (A18).** Resolved by probes 0.1 and 0.1b (L2, and L3 on the 4 MB board and the test charger). The fallback stays on record in case a later bootloader loses the words: rtc_fast on the PRO CPU first; otherwise the external stop after every update, which needs an owner decision.
- **R2. Every Nova update now stops the controller** for the upload plus about 35 s after the restart, even with no vehicle. This is visible as "paused (firmware update)". It is the price of the guarantee (D2).
- **R3. Hand-over residual** (D5): a wake and a new sleep inside the restart window (1–5 s expected, at most `HANDOVER_MAX_MS`) are resumed. With the button owned, only the controller's delay timer can do that (A20). Flagged to `safety-reviewer`, with the `button_owned` option of D5.
- **R4. Off persistence under the held reserve** (D7): up to the 5000 ms low-heap bound for a full power cut during an upload, gated by probe 0.2.
- **R5. L2 fidelity (probes 0.1, 0.3):** esp-emu keeps RTC memory across the guest's resets, so the hand-over is L2. The simulator does not flag a vehicle plugged in while asleep (no 0x0100), keeps its sleep across `$FR` and models no button or timer wake: those checks are L3 (9.7, 9.9, and the controller-reboot rows of the failure table). A scenario may not rely on the simulator's frozen vflags while asleep.
- **R7. `min_free` under traffic during a collecting store (probe 0.2, L2).** With 4 extra sequential requests during a store, one run in six dipped to 30,756 B, 2,012 B under the 32,768 B floor. **Disposition (review 0.5): accept, with a baseline on main** (task 6.7).
  - **Why accept.** By code, the read cache takes a hot line only while `free − line ≥ CACHE_HOT_RESERVE` (floor + `CACHE_HTTP_HEADROOM`), whatever the upload reserve (`storage.rs:237-291`). So in both regimes the cache stops at the same point, and the held reserve changes how often a store runs near that point, not how deep it goes. The headroom is sized for an upgrade and an Off, or two plain requests. "Three or more fresh connections at once" is the residual that `storage.rs:241-245` already documents, which probe 0.2's traffic hit. HTTP buffers are floor-gated (`try_buffer`), but the radio, the network stacks and core 1 allocate from the same heap without that check, so "the floor is approximate by their size" (`firmware/esp32/src/http.rs:300-313`). Which allocation crossed the floor is **unverified**. The floor is a margin, not an allocator limit: no reset was seen.
  - **Why it is safe under the hold.** Suppose the dip ever ended in an allocation failure, which resets the unit (`http.rs:304-306`). During a proven hold the controller is asleep, the reset writes no note, and the new boot latches an external stop. An Off store cut that way leaves no charge either. Only a full power cut is exposed, which owner Q2 accepted.
  - **Rejected:**
    - bound the cache's admission by the upload state: it slows the Off store and touches `m1-config` D7's tuning for a residual that predates this change;
    - raise `HEAP_RESERVE_HELD_BYTES`: it does not move the cache's stop point.
  - **Baseline decision rule.** Task 6.7 runs the probe's traffic method on main (full reserve, 2 streams + upload + 4 extra requests during a store, 12 runs).
    - If main also dips under the floor, the residual is `m1-config`'s and is recorded there.
    - If main never dips while this change does, the held reserve is involved after all. Group 4 then stops until the architect and the owner decide.
- **R6. Flash:** estimated under +3 KB on `release esp32` (unverified, task 3.6 measures it). Headroom is 38,160 B on main (`m2-mqtt-client` A7). If `m2-mqtt-client` lands first (`minimq` +28,896 B, its A19), about 9.2 KB is left, still enough.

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

## Open Questions (owner)

All three answered by the owner on 2026-12-19 (task 0.4). No design change was needed: each answer accepts the recommended option.


- **Q1.** After an unplanned reset during an upload (crash, watchdog, ESP32 brownout), the controller stays asleep and the new boot reports an external stop: the user must resume. Recommended (conservative). The alternative is a note refreshed from every snapshot, which also resumes after a crash. Its residual: a user pause in the last 0.5 s before the crash is resumed. Do you accept the conservative choice? **Answer (2026-12-19): yes.** No hand-over after an unplanned reset.
- **Q2.** Under a proven hold, an Off made during an upload may be stored with the low-heap latency: at most 5000 ms, about 1 s measured at L2 and about 3.3 s at worst on the classic chip. Its only exposure is a full power cut in that window. This frees about 12 KB, so the upload fits beside 3 streams or 2 streams + MQTT. Do you accept the relaxation (D7)? **Answer (2026-12-19): yes.** Group 4 still depends on probe 0.2's decision rule.
- **Q3.** A vehicle connected but not charging (state B) is accepted and held during the upload. Its charge resumes about 35 s after the restart. Do you confirm, rather than refusing it like a charge? **Answer (2026-12-19): yes.** State B is accepted and held.
