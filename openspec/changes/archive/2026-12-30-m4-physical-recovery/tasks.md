# Tasks

## 0. Evidence and review before implementation

- [x] 0.1 Identify GPIO0 wiring, polarity, pull and USB interactions from board documents. (Design, Context. Classic ESP32 `openevse_wifi_v1` boards only; every other build leaves the input unused. Upstream notes report no auto-reset wiring on the module's USB. What only a board can show is in 4.1.)
- [x] 0.2 Architect review of the design and deltas against the merged code; blocking findings corrected in the text. (2026-12-30: poll age, LED tick, radio task, restore moved out, `local-api` delta.)
- [x] 0.3 Safety review of D3 and the reset requirements before their implementation. (2026-12-30: nothing blocking; hidden hard fault, deadline order, console option, silent refusal and end of window during an upload corrected in the text.)

## 1. Gesture and feedback

- [x] 1.1 [L1] `BoardButton` (D1). Test every threshold on both sides, bounce, gaps, startup held, stuck input, late confirmation, backwards time. Property-test I1 on arbitrary traces.
- [x] 1.2 [L1] Stages in `StatusLed` and `ScreenMaker` (D4), both languages: transitions, 16 characters, rest, zero brightness, end of the gesture, I5 with faults and badge events.
- [x] 1.3 [L2] `button` task, `cfg(button_driver)` and the `/debug/button` hook, behind `hooks::installer_gate` like the others. Check the stages in the log, and that the release build has no hook.

## 2. Temporary access

- [x] 2.1 [L1] Window in `WifiPolicy` (D2): repeat, expiry with and without a station, reconnection inside the window, end during an upload, setup join and its restart, fallback, no stored network, refused radio.
- [x] 2.2 [L2] Request with a connected station: access point up, password, station back, expiry, no restart; during a scan and during an upload. Record the time to open and the lowest free heap. (2026-12-30, esp32s3 in the emulator: open 462 ms after the release, station back 925 ms after it, closing 462 ms; lowest free heap 67,052 B. The emulator does not report the phone as a client; the password is proven by what is served.)

## 3. Physical reset

- [x] 3.1 [L1] `submit_exclusive_at_board`, `unplugged_at_rest` and `BoardReset` (D3, I3): each refusal, both orders of the races with HTTP reset, upload, restart and installer command, stale or reordered answers, relay, plug-in, full queue, timeout (a late turn included), link lost, Off kept; 0xFE with the hard-fault flag refused at `begin` and at `settle`; a unit cut after the installer record was erased takes the gesture again and completes. The HTTP reset still needs its PIN. Lost credentials: reset accepted, locked after a cut at any step.
- [x] 3.2 [L2] A complete reset by the button, then first setup: old credentials and input token refused, badges, energy and history cleared, no charge asked before commissioning. (2026-12-30: erase ordered 0.5 to 0.75 s after the start; the first charge after the setup needs a Resume.)
- [x] 3.3 [L2] Refusals on the firmware: connected car, link down, upload. No erase, and no later action.

## 4. Documentation, integration, hardware

- [x] 4.1 [L3] Owner: levels of the button (it cannot be reached with the enclosure closed: owner, 2026-12-30), normal start after a release, and whether a button held during a software restart stops the start. (2026-12-30, owner, 4 MB board: both levels read, normal start after a release, and a restart with the button held starts in 3.6 s, boot mode 0x13, with no action from the held button. A power-on with the button held was not tried: the ROM then waits for a download.)
- [x] 4.2 Guides, English and French: the two gestures, the light and the screen, who may open the enclosure, access-point password and open pages, "You lost the installer password", what is erased, what to do without a restart after 2 minutes, USB fallback, claiming the unit again.
- [x] 4.3 `tools/check.sh` on the merged tree; image sizes of `release esp32` and `test esp32s3`; one code review per group, safety review of group 3. Map I1 to I5 to their tests. (2026-12-30, on 6f081441: every area passed; L2 `test_board_button.py` and `test_reset.py` 19 of 19 on esp32s3. `release esp32` 1,396,976 B, `test esp32s3` 1,448,544 B.)
  - I1: `i1_one_gesture_one_action` and the bounds in `evse-core/tests/board_button.rs`; `a_reset_from_the_board_waits_for_no_installer_command_and_lets_none_in` in `api/tests/handlers/controller.rs`; `scenario_remote_request_during_confirmation` in `reset/at_board.rs`.
  - I2: `config/tests/wifi.rs` (`scenario_physical_access_with_the_station_connected`); L2 `test_scenario_the_default_password_fails`.
  - I3: `rapi/tests/unplugged_at_rest.rs`; `each_condition_of_the_proof_is_needed`, `scenario_a_vehicle_or_an_unknown_state`, `scenario_link_lost_after_off` in `reset/at_board.rs`; L2 `test_scenario_reset_refused`.
  - I4: `reset_interrupted_after_any_step_is_safe` and `reset_with_lost_credentials_opens_no_claim_before_its_end` in `config/tests/manager.rs`; `a_reset_cut_after_any_step_is_completed_by_a_new_gesture`.
  - I5: `a_fault_hides_the_recovery_stage` in `status_led.rs`; `a_recovery_prompt_hides_neither_a_fault_nor_a_badge` in `screen.rs`.
- [x] 4.4 [L3] Owner, dev board on USB with the simulated controller: light and screen stages, a cancelled reset changes nothing, access point from a phone, its end and the station back. (2026-12-30, owner, 4 MB board, ESP32 v1.0, image 6f081441, real button and light, simulated controller and its screen: one, two and three flashes with their prompts; access point up about 3 s after the release, joined by a phone, closed after 5 min with the station still up; an arming left alone ended after 15 s and erased nothing.)
- [x] 4.5 [L3] Owner, same bench: reset refused with a simulated vehicle, then a full reset and first setup. Without a simulated controller the board refuses by design. (2026-12-30, owner, same bench: refused with a vehicle connected, nothing erased; without it Off, erase and restart within about 5 s of the release, then first setup from a phone with a new password, energy total from 6,039 to 0 Wh, history, badges, MQTT and input token empty, paused until Resume. The refusal with the link down is L2 only.)

## Workflow follow-up

- At archive, update the README roadmap and the measured size in the same commit.
