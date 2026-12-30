# Design

## Context

Checked against the merged code on 2026-12-30 (architect review, task 0.2). Nothing was measured on a board.

| Fact | Evidence |
|---|---|
| The Wi-Fi board's button is GPIO0, pressed = low, pull-up. Nova does not use the pin. Position in the enclosure and behaviour at a software reset: unverified, task 4.1. | upstream `platformio.ini:169-170`, `emonesp.h:41-53`, `docs/user/troubleshooting.md`; `firmware/esp32/src/main.rs` |
| A change of radio mode stops and starts Wi-Fi: the station drops when the window opens and when it closes. A refused configuration leaves the driver stopped. | esp-radio 1.0.0-rc.0 `wifi/mod.rs` (`set_config`) |
| The `wifi` task does one thing at a time: an attempt lasts up to 20 s, a scan 5 s. `station_connected` closes the access point unless `keep_ap`. | `firmware/esp32/src/wifi.rs`, `crates/config/src/wifi.rs` |
| An idle controller is polled every 5 s and a reading counts for 15 s. | `crates/evse-core/src/charger/inputs.rs` |
| Under the boot lock the controller does not read the pilot: "no vehicle" then proves nothing. | `crates/rapi/src/link/installer.rs` |
| The HTTP reset accepts a link that is down as a pause. The board reset must not. | `crates/api/src/reset.rs` (`stopped`) |
| A numbered status read exists: only the reply to a `$GS` sent after the request counts. | `firmware/esp32/src/{ota,shared,control}.rs` (`STATUS_REQ`) |
| The LED task ticks every 250 ms. Only a hardware release drives the LEDs. | `crates/evse-core/src/status_led.rs`, `firmware/esp32/build.rs` |
| Release image 1,389,056 B, 33,808 B under its gate. | `openspec/changes/m3-http-inputs/tasks.md` (6.1) |

## Goals / Non-Goals

Provide a deliberate local choice with no new privilege on the network. Keep the existing reset sequence and the USB fallback for broken or unsupported units. Never require holding GPIO0 at boot. Restore is not covered here: `m5-config-backup-restore` states how it excludes this reset.

## Decisions

**D1. Gesture.** `evse_core::board_button::BoardButton` is pure: `sample(now_ms, pressed) -> Option<Gesture>` and `stage() -> Option<Stage>` (`Access`, `Reset`, `Confirm`). It starts disarmed until a stable release, debounces 50 ms, rejects backwards time and gaps over 500 ms, and gives at most one action, on a release. A single long hold could erase on a jammed switch, and the release keeps GPIO0 high at the restart. A `button` task on core 0 samples every 20 ms and publishes the stage in an atomic for the `led` task. `cfg(button_driver)` follows `rfid_driver`: classic ESP32 except the emulator image. The other test images take a simulated level from `POST /debug/button {"hold_ms": n}`.

**D2. Access.** `WifiPolicy` gets one optional end of window in RAM (`open_ap_window(now_ms)`, `radio_refused()`). `station_connected` keeps the access point while a window is open or `keep_ap` is set; `poll` closes an expired window by the normal rules, but not while `Slots::is_held`: it closes once the hold ends. The request reaches the `wifi` task as a `Signal<u64>` with its time, taken from the main loop between operations, dropped after 30 s, on a pending restart, or while a reset or an upload holds the command path (`Slots::is_held`, checked at the press and again when the request is applied). A request that waited for a scan leaves 500 ms for its answer to go out before the radio restarts. A refused access point gives the station back at once. A permanent access point would extend access to every open page. A radio change stops core 0 for about 460 ms (L2), close to the 500 ms that cancel a gesture: a gesture made at that moment may be lost, never misread.

**D3. Reset.** `api::reset::board::BoardReset`, beside `ResetFlow` and without `InstallerAuth`: it makes no session, and `begin` takes by move the reset gesture, a type that only `BoardButton` can build, so no route can reach it.
- `begin` checks writable storage, loaded settings and `unplugged_at_rest` (link up; state 0x01 or 0xFE and vflags both from a current reading; `vehicle_presence` = `Some(false)`; flags 0x0002 hard fault, 0x0040 relay closed and 0x4000 boot lock all clear; missing vflags refuse). A sleep command writes 0xFE over a fault, and 0x0040 is the relay command, not its contact: a welded relay shows only as the hard fault, and only if it was detected before the sleep (else at the next wake; the erase energizes nothing). Then `Slots::submit_exclusive_at_board` takes the latch and queues Off in one critical section, refusing a latch, a switch, an upload, an update hold, a pending restart or a running installer command.
- After the Off reply `settle` asks for a numbered status read, again every 1000 ms. Each turn checks in this order: 10000 ms since the reply have passed: give up; link not up, in the snapshot or in the reading, or a last reading that is not unplugged at rest: end (`stopped()` accepts a link down, so this comes first); then accept only when `stopped()`, the answer to its own latest request, observed at most 2000 ms ago, and `unplugged_at_rest` all hold. A plug-in after that reading is not seen before the erase: mode Off and the latch hold, so no charge starts.
- The acceptance, `console_path::factory_reset_accepted()` (the console option goes off), the drop of the `EraseOrder` and the wake of the `config` task follow with no `.await` in between. From there everything is the HTTP reset's: `EraseOrder`, `Latch::Erasing`, the `config` task as only eraser, the restart holds, the reader's quiet periods.
- The `button` task drives the flow every 250 ms. A gesture made meanwhile is lost.
- The controller still sleeps after the restart, and the erased unit holds that as a user pause, as after the HTTP reset: after the first setup someone presses Resume once. A controller that was switched off and on is awake, and the unit starts as a new one.
- Lost credentials do not refuse the reset (owner, 2026-12-30): the button is their recovery, before USB. `RESET_ORDER` erases the credentials last so that a cut leaves the unit claimed, which fails when they are already missing. In "recovery required" the manager therefore follows `LOST_CREDENTIALS_RESET_ORDER`: the installer record goes last, and while it is there the unit takes no PIN and starts in Off. Read-only storage still needs USB. Residual: after a cut late in that order the limits remain while the access-point password is the default one, so someone nearby can choose Normal and charge within the installer maximum, until the gesture is repeated.
- As with the HTTP reset, the image need not be marked valid. Before the mark, the restart that ends the reset may bring back the previous version, unconfigured.

**D4. Feedback.** The stage is one more input of `StatusLed` and `ScreenMaker`. LEDs: the state colour on the existing 250 ms tick, in a cycle of 8 ticks lit on tick 0, then 0 and 2, then 0, 2 and 4; the cycle restarts when the stage changes. Fault precedence and the brightness settings stay (at 0 % nothing shows). LCD, 16 characters: `Release: Wi-Fi` / `Lacher: Wi-Fi`, `Release: reset` / `Lacher: reset`, `Hold 3 s: erase` / `3 s pour effacer`. The 3 s aim inside the confirmation window of 2 to 5 s. The display and the LEDs have no authority over the gesture.

## Risks / Trade-offs

Physical access can destroy all settings. The default access-point password and open pages can expose controls. The guides explain both, who may open the enclosure, claiming the unit again at once, and the USB fallback. A refused reset is silent, and may leave the charger in Off. The guides say: wait 2 minutes; if the charger has not restarted, switch its supply off and on. If it then asks for the first setup, it was erased. If not, choose the mode again, then repeat the gesture without a vehicle. A mode change interrupts MQTT and HTTP for a few seconds; the existing expiry per source applies.

| Step | Failure or stale input | Power cut or restart request | Concurrent request |
|---|---|---|---|
| Sample and prompt | Invalid samples cancel | Gesture forgotten | Remote events cannot confirm |
| Open or close the access point | Refused: station restored, request dropped | Window lost, stored network at boot | Waits for the scan, join or attempt, 30 s at most; ignored during an update or a reset |
| Reserve and send Off | Refused or queue full: latch released | Before Off is stored, the previous mode returns | One latch, one winner |
| Prove and order the erase | Vehicle, fault, link lost, timeout: no erase, Off stays | Restart waits for the verdict; nothing resumes at boot | Every command refused by the latch |
| Erase and restart | The HTTP reset's retries and warning; a step that never succeeds keeps the latch until a power cut, which is safe | Every prefix is safe (`m1-config` D8; with lost credentials D3: locked and in Off until the installer record goes) | Latch held to the restart |

**Invariants.** I1. One gesture gives at most one action. I2. The temporary access changes no credential, permission or charge rule. I3. No erase by the button without a link up and a reading, requested after Off, that shows no vehicle and an open relay. I4. After a cut at any step, nothing resumes by itself and no charge starts that the stored state did not allow. I5. Recovery never hides a controller fault.
