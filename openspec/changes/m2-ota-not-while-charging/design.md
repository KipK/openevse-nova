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
| A10 | Upload order today: `admit` on the headers (latch, hub slot, early heap check), the PIN check, `Block::take` (heap rule again), then the body reader with 300 s total and 10 s idle bounds that start at its creation. Every refusal releases the latch by drop. From the switch request on, the `Upload` belongs to the `config` task | `crates/api/src/firmware_update.rs:140-183`, `:297-366`; `firmware/esp32/src/http/upload.rs:49-51`, `:150-200`; `firmware/esp32/src/ota.rs:16-21` |
| A11 | Heap rule: `HEAP_RESERVE_BYTES` = `CACHE_HOT_RESERVE` (32 KB HTTP floor + HTTP headroom) + 24 hot lines × 512 B (12,288 B) + the cache slot table. Measured totals: work block 5,544 B + reserve 56,229 B = 61,773 B. Without the hot lines: 43,941 B reserve, 49,485 B in all | `firmware/esp32/src/ota.rs:88-101`; `firmware/esp32/src/storage.rs:238-256`; `m2-phases-energy-meter` design A16 |
| A12 | L2 heap ladder (esp32s3 `test`, station): free at rest is 63,996 B with 2 streams and 58,460 B with 3. An upload running costs 9,936 B. The 3-stream upload is a measured 503 `busy`. The lowest `min_free` is 52,084 B, over the 32,768 B floor. Owner requirement: an upload is admitted beside 2 streams | `m2-phases-energy-meter` design A16; `tests/l2/test_stream_heap.py` |
| A13 | Off latency behind a collecting store: 589 ms with the 24 lines and 1,041 ms with none (L2, `m1-ota` D7); not reproduced on this tree by probe 0.2 (492 ms and 538 ms, same method, not bisected). The uncached collecting store took 3,287 ms at rest on the classic chip (L3, `m1-config` D6). Specified bounds: 1000 ms with the 24 lines, 5000 ms "when heap is low" (owner decision 2026-12-12, provisional) | `openspec/changes/archive/2026-12-14-m1-ota/design.md:29`; `archive/2026-12-18-m1-config/design.md:103`; spec config "Settings survive a restart", "Storage latency when heap is low" |
| A14 | An Off applies to the charger without waiting for its store. Only its persistence is late | spec config "Off applies before it is stored" |
| A15 | During an update, the `config` task serves every due configuration `Op` before each update flash call, so an Off made before the switch is stored before the `otadata` erase | `m1-ota` D6 "Priority"; spec firmware-update "An Off during an update is stored within the configuration bound" |
| A16 | The restart waits at most 2000 ms for the observation, store and flush conditions. An unattended restart waits up to 60 s, "far above the 5000 ms of a degraded Off store". The last check runs after the log flush with no `.await` before the reset. The switch's restart is requested 3000 ms after the switch | `firmware/esp32/src/restart.rs:6-27`, `:65-71`; `crates/api/src/reset.rs:141-162`; `crates/nvs-map/src/ota_plan.rs:159` |
| A17 | esp-hal 1.3.0 has `#[ram(unstable(rtc_slow, persistent))]` statics. They are zeroed only when the reset reason is `ChipPowerOn` or unknown, and kept across `software_reset()`, watchdog resets and deep sleep. A brownout can leave garbage, so the data needs a check. Allowed types are `Persistable`, which includes `portable_atomic` atomics | `esp-hal-procmacros-0.24.0/src/lib.rs:97-121`, `src/ram.rs:199-203`; `esp-hal-1.3.0/src/soc/mod.rs:228-233`, `src/lib.rs:640-666` |
| A18 | **Probe 0.1 (2026-12-19), L1/L2; bootloader retention still unverified (probe 0.1b, L3).** esp-hal 1.3.0 places a `#[ram(unstable(rtc_slow, persistent))]` static in `.rtc_slow.persistent`, first in RTC slow memory: `0x50000000` on esp32 and esp32s3, `.rtc_slow.text/data/bss` empty. A non-`mut` `portable_atomic::AtomicU32` compiles with no `unsafe` in Nova's source (esp-hal implements `Persistable` only for `portable_atomic`'s atomics and arrays of them, so `firmware/esp32` adds the already-locked `portable-atomic =1.15.0`). `cargo test -p rapi --test unsafe_policy` passes, but it scans host members only, not `firmware/esp32`. The address was identical in eight builds (esp32 and esp32s3, two version suffixes, `force-single-core` on and off). Each persistent static is its own input section, so the order of two statics is the linker's: the address is stable only while the note is the **only** persistent static of the image (one `[AtomicU32; 2]`), which `build.sh` checks (symbol at `_rtc_slow_persistent_start`, task 3.6). **esp-emu keeps the words** across the guest's `software_reset()` (installer restart) and across an OTA switch restart (image A writes, image B, another build, reads), and read-and-clear leaves zero for the next boot (L2, esp32s3; the classic chip is `nm` only). **Hardware (probe 0.1b, partial, L3, 2026-12-19):** the words survive the installer restart and the OTA switch restart on the 4 MB v1.0 board under the upstream 4 MB bootloader and on the test charger (16 MB, bootloader left by upstream v6.0.0). The first boot after an older image read random words, which the magic + complement check rejects. After an owner power cycle of the armed 4 MB board the words read zero (`reset_reason` 1). The 16 MB v3.0 dev board (IDF 5.5.5) is not run: owner decision, same behaviour | probe 0.1, branch `probe/m2-ota-not-while-charging` 6679c65c (`tests/l2/probe_0_1_rtc.py`); `esp-hal-1.3.0/src/lib.rs:649-666`, `soc/mod.rs:228-233`; probe 0.1b |
| A19 | The controller's `Sleep()` sets the pilot to steady +12 V (no PWM, so no vehicle can start charging) and opens the relay once the vehicle opened its contacts. The sleep is controller RAM state, so an ESP32 reset does not change it. The EV-connected flag stays valid while asleep (source read; L3 task 6.6 of `m1-ota` still open) | `../open_evse/firmware/open_evse/J1772EvseController.cpp:748-767`; `m1-ota` design "Controller vehicle flag", D5 "Open (L3 task 6.6)" |
| A20 | **Probe 0.3 (2026-12-19): controller L1 (source), simulator L2.** Controller: heartbeat expiry only lowers the current to the fallback, never sleeps, wakes or changes the state (`../open_evse/firmware/open_evse/J1772EvseController.cpp:2408-2426`). A sleeping controller wakes only by `$FE` (`rapi_proc.cpp:308-309`), a short press or menu exit (`main.cpp` ~2150, 2220) or its delay timer (`main.cpp:2334-2345`), all through `Enable()` (`:710-724`). Sleep is RAM state (`Sleep()` `:748-767`, no EEPROM): a controller reboot loses it, and nothing on the controller reacts to UART silence, so an ESP32 reset leaves it asleep. A plug-in while asleep stays 0xFE with the pilot at +12 V (`:748-752`, `:1484-1526`), so no state C; EV connected is `ECVF_EV_CONNECTED` 0x0100 (`J1772EvseController.h:110`). Not read: `$SB` and the boot-lock wake path, the `GetVFlags` mapping while asleep (L3 task 9.9). Simulator, pinned `sha256:098acf70` (8.2.3), L2: `$FS` from A, B and C each give state 0xFE with the vflags frozen at their value before the sleep (`0000`, `0100`, `0140`, so the charging flag 0x0040 stays set after C); a plug-in while asleep stays 0xFE, never C. **Simulator gaps:** a vehicle plugged in during the sleep shows vflags `0000`, not 0x0100 (`evse.py:506-507,679-681`); the sleep survives `$FR` (`evse.py:446-`), while the real controller loses it; no button or delay-timer wake. Scenarios that need these are L3 (group 9) | probe 0.3, branch `probe/m2-ota-not-while-charging` 6679c65c (`tests/l2/probe_0_3_sleep.py`); explorer source reading |
| A21 | A foreign switch requires a fresh no-vehicle reading at identification and on a `$GS` sent after the final check began. Identification happens before any erase | spec firmware-update "Foreign images are switched to only with no vehicle connected", "The final vehicle check uses a reading taken after it began"; `ota.rs:29-35` |
| A22 | The web UI closes its own event stream before an upload, so the uploading page does not see the gate. Other clients (HA, a second viewer) do | spec web-ui "Firmware update closes the stream and shows its own progress" |
| A23 | `m2-mqtt-client` (local branch, not merged): D2 decides from probe 0.1 with `need` = 61,773 + 1,024 B. Rule 3, which the owner accepted ahead of time (Q4), makes the MQTT session yield to an upload: the admission ends the session, waits up to 500 ms and checks again. A settings change ends the session with a DISCONNECT, without the will | `git show m2-mqtt-client:openspec/changes/m2-mqtt-client/design.md` D2, D3, D5, Q4 |
| A24 | `m2-ap-heap-on-demand` (shelved branch) returns about 6,204 B to a station-only unit. While the access point is off, it keeps that much free above the HTTP floor for every HTTP client allocation | `git show m2-ap-heap-on-demand:openspec/changes/m2-ap-heap-on-demand/proposal.md` |
| A25 | Supervision restarts the firmware when the network core makes no progress for 5 s and when the control core makes none for 10 s | spec firmware-runtime "Supervision restarts a hung or crashed firmware" |
| A26 | Estimated upload time: about 45 s for a 935 KB Nova image (estimate, L3 not recorded) | `m1-ota` D6 "Timing" |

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

The upload is refused 409 `charge_in_progress` when the latest charger snapshot is within its maximum age, the link is up, and `status` is `charging` (a fresh state 0x03, A9).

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
- **Input.** Core 0 owns a cross-core cell `UPDATE_HOLD: AtomicU32` (0 = none, else the upload number), next to `SLOTS` in `shared.rs`. Before each input call core 1 calls `charger.hold_for_update(now_ms, number)`, as it does for `hold_local_resume` (A6). It is level-triggered: no command, no queue, no reply to lose.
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
3. **Check again** `charge_in_progress` on the latest snapshot. If charging: 409, with no failed attempt counted and nothing written.
4. **Raise the hold:** `UPDATE_HOLD = number`, through a `HoldToken` that the `Upload` owns. Its drop clears the cell when the latch is released.
5. **Proof wait** (D7), at most `PROOF_WAIT_MS` = 3000 ms, then `Block::take` with the held or the full reserve: 503 `busy` if it fails. The MQTT yield, if `m2-mqtt-client` builds it, runs here (D9).
6. Body, flash and switch, unchanged (`m1-ota` D3–D7).

**Window.** The step-3 snapshot can be up to 500 ms old, and core 1 applies the hold at its next input call. A charge that starts inside that window is paused by the hold, like a vehicle plugged in during the upload. The installer is not refused, since the snapshot showed no charge.

**Rejected:** raise the hold first, then refuse if a reading after it shows a charge. That would pause a running charge for an upload that is then refused. Nova's own resume then waits out the dwell and the minimum off time, a stop of 30 s or more for nothing.

**Uploads with `confirm=foreign-image`** take no hold and keep the full reserve. Their switch follows the no-vehicle final check (A21) whatever image they carry, so a Nova image sent with the flag cannot restart into a charge. Upstream thus never inherits a controller that Nova put to sleep (`m1-ota` D5: upstream's handling of a sleeping controller is not characterised).

### D4. The hold is always released

| Path | Mechanism | Level |
|---|---|---|
| Any refusal or error before the switch (401/403/409/413/415/422/503, `storage_error`, `invalid_body` on stall or 300 s), client gone (future dropped), switch restored | `HoldToken` dropped with the `Upload`, in the same step as the latch (`UpdateGuard`) | L1 token, L2 per path |
| Switch done (or `Unrestored`) | Kept until the reset. The hand-over decides what the new image does (D5) | L1, L2 |
| A drop that never happens (bug, wedged `config` task) | Core 1 stops honouring a number it first saw more than `HOLD_MAX_MS` = 400,000 ms ago. Budget: proof wait 3 s + body 300 s + last sector and switch ≈ 1 s + restart request 3 s + patient restart wait ≤ 60 s (D7) ≈ 367 s | L1 |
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
- **Write.** Only on the restart that follows a switch (`Restart::for_switch`). It runs in the restart's last check after the log flush, with no `.await` before the reset (A16), from the snapshot that check uses. The note is written when that snapshot shows `status == paused` with `paused_by == Nova(Gate)`. That excludes mode Off, a user pause, an external stop and an unknown state, by the precedence of `paused_by` (`mod.rs:1042-1074`). Otherwise both words are written 0. Any Nova gate pause qualifies, not only `firmware_update`: it is Nova's own pause either way, and the new image re-closes its own gates (the heartbeat gate is closed at boot until verified).
- **Read.** In `main`, before the `Charger` is built, the note is read, then both words are written 0. A valid note gives `StartHint::UpdateHandover`. Power-on is zeroed by esp-hal (A17). A brownout or a watchdog leaves at most the previous boot's note, which was already cleared at that boot's start.
- **Effect in the charger.** On the **first** state observation after start, if it shows 0xFE and the hint is present, no external stop is latched. Nova's own gate pause is set instead (`nova_paused`), with cause gate. `$FE` follows by the existing rules: not before the minimum off time from Nova's start (30 s) and not before every gate (the heartbeat included) has stayed open for the dwell. A first observation of anything else, or a controller reboot seen or detected before it, discards the hint.
- **Unplanned resets** (panic, watchdog, brownout, power cut, installer restart, factory reset) write no note. A controller left asleep is an external stop: the user resumes. The owner accepted this conservative choice (Q1, 2026-12-19).
- **Older or foreign images** ignore the note, which gives an external stop.
- **Residual.** In the 1–5 s between the last check and the new image's first reading, the controller is already asleep. A press can wake it, and the reading then shows it active, so the hint is discarded. Only a wake and a new sleep inside that window (two presses, or a wake followed by the controller's delay timer) would be resumed wrongly. That is accepted and flagged to `safety-reviewer`.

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
| Release path (failure) | The Off is applied (no `$FE` in mode Off). Its persistence matters as without an update. The reserve is freed with the work block at that moment |
| 409-refused path | No work block, nothing to reserve |

**Verdict: relax conditionally.**
- **Proof.** A snapshot that echoes this upload's hold (`update_hold.upload == number`) and has `pause_confirmed_at_ms ≥ update_hold.since_ms`: a reading of 0xFE after Nova's accepted `$FS`, received after the hold was applied (A8). The wait polls the snapshot for at most 3000 ms (one `$FS` reply timeout of 2000 ms plus a reading) and ends early on proof.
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
- **The switch's restart becomes patient** (`RestartKind::Unattended`) for every update: under the full reserve it costs nothing.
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

**Which lands first.** This change, at least groups 1–4, should land before `m2-mqtt-client` evaluates its D2 rule (its probe 0.1 can run in parallel). With the hold proven, the requirement row "2 streams + MQTT + upload" needs 49,485 + 1,024 B. Rule 1 then holds if the MQTT session holds at most about 13.4 KB (63,996 − 50,509). No prerequisite and no yield are needed.

**What `m2-mqtt-client` may assume of this change:**
- The upload admission has two reserve figures: held (proven) and full. The requirement row is measured with the hold proven (simulator in state A or B, link up).
- With the hold unproven (link down), the full figure applies. That row may need the yield or answer 503 `busy`, which is acceptable: the UI closes its own stream first (A22), and the link-down case is a repair path.
- If the yield (D2 rule 3) is built, it is called at step 5 of D3: after the hold is raised and the proof wait has ended, before `Block::take`. Then:
  - HA sees the hold through the local API stream (`closed_gates`) regardless of MQTT.
  - Over MQTT, the session ends after the hold took effect, but `<base>/status` is rate-limited (5 s), so the last status published may predate the hold.
  - **Recommendation to `m2-mqtt-client`:** on a yield, publish the current `status` and `availability = offline` before the DISCONNECT, within its 500 ms. A clean DISCONNECT suppresses the will (A23), so otherwise the retained availability would stay `online` for the length of the upload.

**What this change assumes of `m2-mqtt-client`:**
- MQTT memory is taken outside the upload admission. It only lowers `free`.
- MQTT never acts on charging. Future MQTT commands (M3) would be commands and meet the gate.

**Ordering if MQTT lands first:** its D2 keeps 61,773 B. This change then re-measures its row in task 6.7, and the yield call moves to step 5 above.

**`m2-ap-heap-on-demand`:** independent of the gate. Its "recovery reserve above the floor" applies to `try_buffer`, which `Block::take` uses. Whichever of the two lands last re-runs the ladder (task 6.7). The relaxation does not change the HTTP floor or that reserve.

### D10. Code placement (crates)

- **`evse-core`** (no_std): `Gate::FirmwareUpdate`, `Charger::hold_for_update`, `ChargerState::update_hold`, `StartHint` and the first-observation rule in `run_state`, and `charge_in_progress(&ChargerState, now_ms, max_age_ms) -> bool`. All L1.
- **`api`**:
  - `charge_in_progress` in `admission` and as a re-check function;
  - `ApiError::ChargeInProgress`;
  - `HoldToken` in `Upload`;
  - `Heap` with both reserves and `proof(&ChargerState, number)`;
  - the note decision `handover_note(&ChargerState) -> bool`;
  - gate name;
  - `api/openapi.yaml`: gate enum and error code, additive, `api_version` unchanged.
- **Firmware:**
  - `shared.rs` `UPDATE_HOLD`;
  - `control.rs` feeding the hold;
  - `upload.rs` steps 3–5;
  - `restart.rs` note write and patient switch restart;
  - `main.rs` note read and clear, start hint;
  - `ota.rs`: final check also for the foreign flag.
- **`web-ui`:** locales, and the refusal text on the firmware page.

## Failure modes

### Steps that act × fault class

Steps:
- S2: raise the hold (core-0 cell write);
- S3: the gate closes on core 1 and `$FS` goes out;
- S5: body and flash (unchanged, `m1-ota`);
- S6: the switch (unchanged);
- S7: the restart's wait, the note write and the reset;
- S8: the release (cell cleared, gate open, Nova's `$FE` after the dwell);
- S9: the boot (note read and cleared, hint, first reading).

| Step | Error | Power cut | Restart request | Concurrent request | Client gone / cancelled | Stale or reordered input |
|---|---|---|---|---|---|---|
| S2 | Cannot fail (atomic store). Refused before it (409/503): token never created | Nothing kept: normal boot | Installer restart: reset, no note → external stop if asleep | Second upload: 409 `update_in_progress` before S2 (latch) | Dropped future drops the token: cell cleared | Check snapshot ≤ 500 ms old: a charge starting in the window is held (D3) |
| S3 | `$FS` refused or times out: link retry and down rules. Status `unknown`, proof absent → full reserve | Controller and ESP32 reboot fresh; no note | As S2 | Resume → 409 `gate_closed`. Press → refused event. Off → applied. Pause → user pause (no note later) | Token drop reopens the gate. Nova resumes its own pause after the dwell | `$AT 03` trailing the `$FS` is attributed by existing D5 (paused by Nova). The proof needs a reading after the accepted `$FS` (A8) |
| S5 | `storage_error` / 422 / 400: latch and token dropped together. Gate opens, `$FE` after the dwell | Running slot boots; controller fresh | Reset; no note → external stop | Off: served before the next flash call, bound per D7 | Same as error | — |
| S6 | Restored → latch Idle, token dropped (S8). Unrestored → restart at once (S7) | Previous image boots (unchanged D7); no note → external stop if the controller kept power | Waits until the read-back (unchanged) | Factory reset refused 503 from Switched (unchanged) | Config task owns the outcome; hold kept to the reset | — |
| S7 | Note write cannot fail (RAM). Store still failing at 60 s: reset anyway (unchanged `settings_not_saved`) | Before the reset: as S6. After: the note is zeroed by esp-hal at power-on | — | Command applied after the last check is applied but never answered, as on a power cut. A user pause there is resumed by the new image (residual, D5) | Restart requested whatever the client does (unchanged) | Note from the last-check snapshot only, never an older one |
| S8 | Link down at release: nothing sent. Nova's pause survives the link cut and resumes after resync and dwell | Fresh boot | Reset before `$FE`: no note → external stop | Second upload right after: new hold, new number; resume rules restart | — | Gate flapping: at most one `$FS`, no `$FE` within the dwell (existing) |
| S9 | Invalid note: no hint → external stop (today's rule) | Power-on zeroes the note | Panic before the first reading: note already cleared → external stop on the next boot | First reading not 0xFE, or a controller reboot first: hint discarded | — | Hint used only on the **first** observation after start |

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

### Invariants (each has a test task)

- **I1.** While an update hold is in force, no `$FE` and no `$SB` that ends a pause is sent. [L1 proptest 1.4, L2 6.3]
- **I2.** An upload is answered 409 `charge_in_progress` if and only if a snapshot within its maximum age shows status `charging` at admission or at the check after the PIN. An older snapshot or a link not up never refuses. [L1 2.1]
- **I3.** Every end of an upload before the switch clears `UPDATE_HOLD` in the same step that releases the update latch. [L1 2.2, L2 6.4]
- **I4.** A hold number first seen more than 400,000 ms ago no longer closes the gate. [L1 1.2]
- **I5.** Releasing the hold never sends `$FE` before the resume dwell has passed since every gate reopened, nor within the minimum off time. It never ends a user pause, an external stop or mode Off. [L1 1.3]
- **I6.** The note is valid after a reset only if the reset is the restart after a switch and the snapshot of that restart's last check shows paused by Nova for a gate. [L1 2.3, L2 6.6, L3 0.1b and 9.3]
- **I7.** A new image treats a first sleeping reading as Nova's pause only with a valid note, and clears the note before its charger starts. A controller reboot or a first reading that is not sleeping discards the hint. [L1 1.5]
- **I8.** The held reserve is used only on a snapshot that echoes this upload's hold with `pause_confirmed_at_ms ≥ since_ms`. Otherwise the full reserve applies. [L1 4.1]
- **I9.** The hold never raises the permitted current and never reopens another gate. [L1 proptest 1.4]
- **I10.** During a held update the relay log shows only commands of the existing control set, and none of `$SC n M`, `$FF <safety> 0`, `$Z0`, `$FF E`, `$FC`. [L2 6.3]

## Risks / Trade-offs

- **R1. RTC retention under upstream bootloaders (A18).** If probe 0.1 fails on one bootloader, choose in this order:
  - rtc_fast on the PRO CPU;
  - otherwise accept the external stop after every update and tell the owner. Every update would then leave the charger asleep, which is a product regression, so this needs an owner decision before group 3.
- **R2. Every Nova update now stops the controller** for the upload plus about 35 s after the restart, even with no vehicle. This is visible as "paused (firmware update)". It is the price of the guarantee (D2).
- **R3. Hand-over residual** (D5): a wake and a new sleep inside the 1–5 s restart window are resumed. Flagged to `safety-reviewer`.
- **R4. Off persistence under the held reserve** (D7): up to the 5000 ms low-heap bound for a full power cut during an upload, gated by probe 0.2.
- **R5. L2 fidelity (probes 0.1, 0.3):** esp-emu keeps RTC memory across the guest's resets, so the hand-over is L2. The simulator does not flag a vehicle plugged in while asleep (no 0x0100), keeps its sleep across `$FR` and models no button or timer wake: those checks are L3 (9.7, 9.9, and the controller-reboot rows of the failure table). A scenario may not rely on the simulator's frozen vflags while asleep.
- **R7. `min_free` under traffic during a collecting store (probe 0.2, L2):** with 4 extra sequential requests during a store, one run in six dipped to 30,756 B, 2,012 B under the 32,768 B floor. The cache's headroom (`CACHE_HTTP_HEADROOM`) is sized for an upgrade and an Off; by code reading the cache admission does not read the upload reserve, so the edge likely exists with the full reserve too, but no baseline was measured. The floor is therefore not claimed unconditionally: design review 0.5 and safety review 0.6 decide whether to baseline it on main, bound the cache's admission, or accept it (no reset was seen: the floor is a margin, not an allocator limit).
- **R6. Flash:** estimated under +3 KB on `release esp32` (unverified, task 3.6 measures it). Headroom is 38,160 B on main (`m2-mqtt-client` A7).

## Open Questions (owner)

All three answered by the owner on 2026-12-19 (task 0.4). No design change was needed: each answer accepts the recommended option.


- **Q1.** After an unplanned reset during an upload (crash, watchdog, ESP32 brownout), the controller stays asleep and the new boot reports an external stop: the user must resume. Recommended (conservative). The alternative is a note refreshed from every snapshot, which also resumes after a crash. Its residual: a user pause in the last 0.5 s before the crash is resumed. Do you accept the conservative choice? **Answer (2026-12-19): yes.** No hand-over after an unplanned reset.
- **Q2.** Under a proven hold, an Off made during an upload may be stored with the low-heap latency: at most 5000 ms, about 1 s measured at L2 and about 3.3 s at worst on the classic chip. Its only exposure is a full power cut in that window. This frees about 12 KB, so the upload fits beside 3 streams or 2 streams + MQTT. Do you accept the relaxation (D7)? **Answer (2026-12-19): yes.** Group 4 still depends on probe 0.2's decision rule.
- **Q3.** A vehicle connected but not charging (state B) is accepted and held during the upload. Its charge resumes about 35 s after the restart. Do you confirm, rather than refusing it like a charge? **Answer (2026-12-19): yes.** State B is accepted and held.
