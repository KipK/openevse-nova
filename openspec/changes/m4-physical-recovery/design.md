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

**D2. Access.** `WifiPolicy` gets one optional end of window in RAM (`open_ap_window(now_ms)`, `radio_refused()`). `station_connected` keeps the access point while a window is open or `keep_ap` is set; `poll` closes an expired window, by the normal rules. The request reaches the `wifi` task as a `Signal<u64>` with its time, taken from the main loop between operations, dropped after 30 s, on a pending restart, or while a reset or an upload holds the command path (`Slots::is_held`). A permanent access point would extend access to every open page.

**D3. Reset.** `api::reset::board::BoardReset`, beside `ResetFlow` and without `InstallerAuth`: no route can reach it and it makes no session.
- `begin` checks writable storage, readable credentials and `unplugged_at_rest` (link up, state A or asleep in a current reading, no vehicle, closed relay or boot lock), then `Slots::submit_exclusive_at_board` takes the latch and queues Off in one critical section, refusing a latch, a switch, an upload, an update hold, a pending restart or a running installer command.
- After the Off reply `settle` asks for a numbered status read, again every 1000 ms. It ends at once on a link not up, a fault or a vehicle, before it looks at `stopped()`, which accepts a link down. It accepts only when `stopped()`, the answer to its own latest request and `unplugged_at_rest` all hold, and gives up 10000 ms after the reply.
- The acceptance, the erase order and the wake of the `config` task follow with no `.await` in between. From there everything is the HTTP reset's: `EraseOrder`, `Latch::Erasing`, the `config` task as only eraser, the restart holds, the reader's quiet periods.
- The `button` task drives the flow every 250 ms. A gesture made meanwhile is lost.

**D4. Feedback.** The stage is one more input of `StatusLed` and `ScreenMaker`. LEDs: the state colour on the existing 250 ms tick, in a cycle of 8 ticks lit on tick 0, then 0 and 2, then 0, 2 and 4; the cycle restarts when the stage changes. Fault precedence and the brightness settings stay (at 0 % nothing shows). LCD, 16 characters: `Release: Wi-Fi` / `Lacher: Wi-Fi`, `Release: reset` / `Lacher: reset`, `Hold 3 s: erase` / `3 s pour effacer`. The 3 s aim inside the confirmation window of 2 to 5 s. The display and the LEDs have no authority over the gesture.

## Risks / Trade-offs

Physical access can destroy all settings. The default access-point password and open pages can expose controls. The guides explain both, who may open the enclosure, claiming the unit again at once, and the USB fallback. A refused reset is silent: the guides say that a charger that does not restart within 30 s erased nothing. A mode change interrupts MQTT and HTTP for a few seconds; the existing expiry per source applies.

| Step | Failure or stale input | Power cut or restart request | Concurrent request |
|---|---|---|---|
| Sample and prompt | Invalid samples cancel | Gesture forgotten | Remote events cannot confirm |
| Open or close the access point | Refused: station restored, request dropped | Window lost, stored network at boot | Waits for the scan, join or attempt, 30 s at most; ignored during an update or a reset |
| Reserve and send Off | Refused or queue full: latch released | Before Off is stored, the previous mode returns | One latch, one winner |
| Prove and order the erase | Vehicle, fault, link lost, timeout: no erase, Off stays | Restart waits for the verdict; nothing resumes at boot | Every command refused by the latch |
| Erase and restart | The HTTP reset's retries, warning and 60 s cap | Every prefix is safe (`m1-config` D8) | Latch held to the restart |

**Invariants.** I1. One gesture gives at most one action. I2. The temporary access changes no credential, permission or charge rule. I3. No erase by the button without a link up and a reading, requested after Off, that shows no vehicle and an open relay. I4. After a cut at any step, nothing resumes by itself and no charge starts that the stored state did not allow. I5. Recovery never hides a controller fault.
