## 0. Gate

- [x] 0.1 Design reviews of the first version, by a fresh `architect` and the `safety-reviewer` (2026-12-29). Both found F3b (high). Their other findings are taken over here
- [x] 0.2 This version, read by a fresh `architect` and the `safety-reviewer`. Check: no open high or medium finding. Result (2026-12-29): no high finding and no charge that nobody asked for, beyond R1. The medium ones are corrected here: Nova's own pause taken for a user pause (D1), code left by D2, three specs without a delta, the text of the page. Two are accepted: the delay timer (R3, owner) and the foreign button (R3b)

## 1. Core

- [x] 1.1 Judge of the tests (`charger_support`) set to I1 and I2: an unexplained sleep is a user pause of the harness; an unlock is allowed during any pause, never with a gate that keeps the lock or a foreign button, and the user pause and the mode are the same after it, but after an unseen reset (`crossed_a_reset`, R1, for that one `$SB`). The present checks of the current, the console frame and the timer stay. Models of `charger_health` and `charger_voltage_differential` corrected. Check: with 1.3, the random tests pass at default size, with their coverage counts [L1] Result (2026-12-29): the judge reads the fake controller's own record; the random tests pass at default size, coverage minimums measured again. One opening is excused, the accepted limit R4b
- [x] 1.2 Tests first, one per new or changed scenario, the three cases of D1 and Normal chosen before the first reading included; each present test that names the external stop is judged one by one, and none loses its check of the `$FE`. Check: the new ones fail on the present code [L1] Result (2026-12-29): the first 11 tests of `charger_every_pause.rs` all failed on the old code; those added later were not run on it, the mutations of 1.3 cover them
- [x] 1.3 `run_state.rs`: D1 and D2, `external_stop` and `resume_ends_stop` removed. `mod.rs`: D3, `PausedBy::External` and the code named in D2 removed, `press_stays_paused` judged on the user pause. Check: `cargo test -p evse-core -p rapi`; each condition of D3, and the hold of D1, taken out in turn makes a test fail [L1] Result (2026-12-29): 4381 tests pass over evse-core, api, rapi and config; each condition of D3 and each case of D1 taken out makes a test fail

## 2. Around the core

- [x] 2.1 `screen.rs`, `api` (`paused_by`, `charge_enabled`), the API description. Check: `cargo test -p evse-core -p nova-api` or the crates touched [L1] Result (2026-12-29): the api tests pass; `Paused` has a cause and no author any more, the values of `paused_by` in the API and MQTT are the same but for `external`
- [x] 2.2 Web UI: the value and its two texts removed, the neutral text of a user pause (English and French). Check: the tests of the pages touched, `npm run check`, build, `tools/ui-size.sh` [L1] Result (2026-12-29): 1219 page tests pass, `npm run check` clean; UI 127,065 B, 13 B less than `main`
- [x] 2.3 Guides in English and French: any "paused by the controller" or "paused by the user"; the sentence on the controller's own timer and the minimum version 8.2.3 are written (`206445da`). Check: `tools/check.sh help` Result (2026-12-29): the check passes

## 3. Emulated chain

- [x] 3.1 The tests that assert the old rules: `paused_by == "external"` (`test_ota_handover.py`, `test_ota_rollback.py`, `test_shedding.py`, `test_restart_without_button.py`, `test_vehicle.py`, `test_session_limit.py`, `test_vehicle_wake.py`), the lock kept (`test_shedding.py`, `test_controller_faults.py`, `test_smoke_chain.py`), the text of a user pause (`test_display.py`, `test_mqtt_state.py`), the README. Check: these files pass on `esp32s3` [L2] Result (2026-12-29): these files pass on `esp32s3`. In `test_ota_handover.py` a pause held on a sleeping controller may send one `$FS` (`charge-control`: "at most one `$FS` and no `$FE`"). Also run and passing: `test_ota_hold.py`, `test_reset.py`, `test_console_chain.py`, `test_controller_restart.py`, `test_schedule.py`
- [x] 3.2 A setting is written after the restart of the controller, then of Nova, without a vehicle. Check: a test in `test_controller_faults.py` [L2] Result (2026-12-29): `test_scenario_setting_saved_after_both_restarts_in_off` passes: `$SB` sent, no `$FE`, the setting written

## 4. End

- [x] 4.1 One code review by a read-only `senior-dev` and one by the `safety-reviewer`. Check: no open high or medium finding. Result (2026-12-29): no high finding. One medium, the minimum off time after a first reading of 0x00: not corrected, decided by the owner (R4b). The low ones are corrected
- [x] 4.2 `tools/check.sh` on the final tree, `release esp32` size reported. Check: every job passes [L1, L2] Result (2026-12-29): every job passes; `release esp32` 1,364,272 B, 1,408 B less than `main`

## 5. Hardware

- [x] 5.1 Test charger, no vehicle: in Off, restart the controller, then Nova, and stay in Off. Within a minute the console shows `$GS` without the lock flag 0x4000, no `$FE` was sent, the page says Off, and the controller maximum can be saved. The same in Normal after a pause: "paused" until Resume [L3, owner]
  Run on the test charger (2026-12-29, image `fc6fa47`, controller `D9.0.0.legacy`, no vehicle, console read by the coordinator at the owner's request). In Off and in Normal after a pause, controller then Nova restarted: vflags 4200 until 30.1 s, `$SB`, then 0200, state 0xFE throughout, no `$FE`, the page's status Off, then user pause. The controller maximum was written from 14 to 16 A in Off. The image before (`5641c72`) still had the lock 50 s after the same restarts. Not run: the end of the pause by Resume, refused here because the charger waits for a badge; Off then Normal ended it. Accepted by the owner (2026-12-29)
