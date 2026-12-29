Base: after `m4-session-history`. If `m4-rfid` is archived first, its gate holds the short charge like any other; add its scenario then.

No vehicle that needs this is available (owner, 2026-12-28): no task here waits for one.

## 0. Gate

- [x] 0.1 `architect` that did not write this design, then `safety-reviewer`. Check: no open high or medium finding. Architect done on 2026-12-28: 2 high, 6 medium, 6 low, all folded in. `safety-reviewer` the same day: 0 high, 6 medium, 5 low, all folded in and checked by the coordinator; no second round, for want of a high finding. The review of group 2 looks at them again in the code
- [x] 0.2 Coordinator, before any code, on the test charger without a vehicle, during a user pause, on the console: `$FD`, `$GS` (ff), `$G0` (2), `$SC 6 V`, `$GC` (6 A), 60 s later `$FS`, `$GS` (fe); then a resume. To put back if it is refused: power off for 10 s. Check: answers noted here; one that differs from F4, F5 or F7 reopens the design [L3]. Done 2026-12-29, after the code, by the coordinator over Wi-Fi on 192.168.1.147 (D9.0.0.legacy, no vehicle): `$FD` ok, `$GS` ff, `$G0` 2, `$SC 6 V` ok, `$GC` 6 A; 60 s later `$GS` still ff; `$FS` ok, `$GS` fe, `$G0` 0. As F4 and F5 say. F7 only in part: the current was 6 A before, and the console refuses a higher one during a pause. The Resume was refused, for want of a badge

## 1. Link

- [x] 1.1 `senior-dev`, `rapi`: the controller model of the tests gets 0xFF as in F2 to F8 (relay, pilot, frozen flag), no `$AT` for 0x00, and can wake by itself. The invariants are judged on its relay and state, not on what the link believes. Check: `cargo test -p rapi`; the present tests pass unchanged [L1]. Done 2026-12-29: 263 unit tests and every test file of the crate pass; the link tests of `main` are unchanged, only the shared model grew
- [x] 1.2 `senior-dev`, `rapi`: the step before `$FE` (D4, D5). Tests first, one per scenario of `rapi-link` and of the switch-off in `vehicle-wake`; the random invariants with and without a switch-off, with stalled turns, late `$AT`, lost replies and console `$FD`. Check: `cargo test -p rapi` at default size; a `$FD` sent on a closed relay, and a 0xFF left under a pause, each fail a test [L1]. Done 2026-12-29: `link_switch_off.rs`, 24 tests. Each protection broken on purpose fails tests: relay flag, 0xFF of Nova, number of tries, badge gate, switch-off time

## 2. Core

- [x] 2.1 `senior-dev`, `evse-core`: the 0xFF of a try counts as asleep in every place that D6 names, and a console `$FD` in none; the first reading after a start (D6), the status (D8). Check: one test per scenario; random tests with a crash of Nova during the switch-off [L1]. Done 2026-12-29
- [x] 2.2 `senior-dev`, `evse-core`: `charger/wake.rs`, the table of D2. Check: one test per row and per scenario, a lost `$FS` included, the times of D3 in one test from the first start to `no_answer` [L1]. Done 2026-12-29: `charger_wake.rs`, 48 tests with those of 2.1 and 2.3
- [x] 2.3 `senior-dev`, `evse-core`: the short charge (D7). Check: one test per scenario; random tests of its invariant [L1]. Done 2026-12-29, badges of `m4-rfid` included in the random sequences
- [x] 2.4 `senior-dev`: with both options off, the frames are the same as before the change, on random inputs. Check: passes at default size [L1]. Done 2026-12-29: `compare-frames.sh main`, same frames, with slots, Boost, badges and faults in the sequences
- [x] 2.5 One review of groups 1 and 2 by a read-only `senior-dev`, and the `safety-reviewer`. Check: no open high or medium finding. Done 2026-12-29 after the rebase on `m4-rfid`: `safety-reviewer` 0 high, 0 medium, 4 low; `senior-dev` 0 high, 1 medium (no random test with badges), 5 low. All fixed, or accepted in the design

## 3. Around it

- [x] 3.1 `rust-dev`, `config` and `api`: the entry of the system record, `GET` and `PUT installer/wake` on the page Vehicle, `system_digest`, `vehicle_wake` in the state, `api/openapi.yaml`. Check: `cargo test -p config -p api`, access tests included; a record of an earlier image loads with both options off [L1]. Done 2026-12-29
- [x] 3.2 `esp-firmware-dev`: the glue. Check: `firmware/esp32/build.sh release esp32` and `test esp32s3`, `NOVA_LINT=1`; image size recorded here [L1]. Done 2026-12-29: `release esp32` 1,364,560 B (gate 1,422,864, headroom 58,304), `test esp32s3` 1,415,104 B, lint clean for both
- [x] 3.3 `web-ui-dev`: the two switches, the sentences of the Charge screen, its pause button kept while the presence is unknown during a try, the guide "vehicle" in both languages, with what to report and where. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` recorded here; texts read by the owner [L1]. On 2026-12-29: checks pass, 1220 tests, 176 in the browser; UI 126,382 B gzipped of 131,072 (-4,533 B, the message keys are bundled once). The owner accepted the texts the same day
- [x] 3.4 `rust-dev`, `tests/l2`: a vehicle that stays in B through both tries; one that starts at the second offer; a pause during the switch-off; Nova restarted during it, then a resume; the short charge in mode Scheduled; both options off. Check: pass in the emulated chain [L2]. Done 2026-12-29: the six tests of `test_vehicle_wake.py` pass on `esp32s3`; the one of the short charge after its check was limited to the time from the plug-in on (Nova still sends the full current to the sleeping controller before it reads the plug-in)
- [x] 3.5 `v1-real-charger-validation`: a group "Vehicles that fall asleep, by users after the release", which does not hold the release: for each model, the pause that failed, which option helped, at which try. Check: `openspec validate v1-real-charger-validation --strict`. Done 2026-12-29

## 4. End

- [x] 4.1 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]. Done 2026-12-29 on `bb4c8939`, in three runs to spare the memory: `firmware l2`, `ui`, `soak host api help`, all passed; besides, `test_stream_heap.py`, `test_api_routes.py` and `test_auth.py` on `esp32s3`

## 5. Hardware

- [x] 5.1 Coordinator, on the test charger without a vehicle: both options stored, kept after a restart, protected like the page; a pause and a resume send no `$FD`. Check: noted here [L3]. Part, 2026-12-29: on 192.168.1.147 both options stored, kept after a restart, 401 without the password, then turned off again. Pause and resume: no `$FD` on the 4 MB dev board with the simulated controller, without a vehicle; the same board gives both tries (63 s, 10 s off, 30 s off, `no_answer`), a start at the first try and the short charge (8 A, 30 s). The owner then tested the test charger with a real charge the same day: all ok
- [x] 5.2 The owner's remarks from that charge: a pause from before the plug-in only puts the short charge off; 8 A shown during it, with its own sentence; mode Solar or Scheduled ends a user pause. Check: `cargo test --workspace`, `npm test`, `test_vehicle_wake.py` and `test_schedule.py` [L1, L2]; the owner tries again on the test charger [L3]. On 2026-12-29: L1 and L2 pass (14 tests in the emulated chain), same frames as `main` with both options off, 176 tests in the browser; `release esp32` 1,365,024 B. The owner tried again on the test charger with a vehicle, on `c83b93a`, the same day: all works
