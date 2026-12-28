**Postponed by the owner on 2026-12-28**, reduced to the short switch-off before a restart, until a real vehicle needs it.

Base: after `m4-controller-display`. Nothing below 0.1 starts before 0.1 has found a vehicle.

## 0. Gate

- [ ] 0.1 **Owner or a tester**, with a vehicle, no new code. Comes for free with tasks 2.19 and 7.9 of `v1-real-charger-validation`: when a vehicle does not start after a long pause (Nova has sent `$FE`, the status stays "connected" for 5 min), from the debug console, once it is turned on in Settings [L3]:
  1. `$GS`: expect state 02, the flag 0x0100 set and the flag 0x0040 clear;
  2. `$FD`, then `$GS`: expect state ff;
  3. 60 s later (the console asks for it), `$FE`, then `$GS` every 10 s for 2 min: does it reach 03, and does the vehicle draw current?

  To put back: `$FE`; if it is refused, power off the charger for 10 s. Record the vehicle, the length of the pause and each answer.
  Check: at least one vehicle starts after step 3 and not before. If none is found, the change stays here; if vehicles start without it, it is withdrawn
- [ ] 0.2 `safety-reviewer` on this design. Check: no open high or medium finding

The probe without a vehicle (`$FS`, `$FD`, `$SC 6 V`, `$GS`, `$FE`) is dropped: the source settles each of its questions (F1 to F7). 4.1 confirms them in passing.

## 1. Link and core

- [ ] 1.1 `senior-dev`, `rapi`: the controller model of the tests gets 0xFF as in F2 to F8 (relay, pilot, frozen flag). Check: `cargo test -p rapi`; the present tests pass unchanged [L1]
- [ ] 1.2 `senior-dev`, `rapi`: the step before `$FE` (D2, D3). Tests first, one per scenario of `vehicle-wake` and `rapi-link`; the random invariants with the option on and off. Check: `cargo test -p rapi` at default size; a `$FD` sent on a closed relay, and a 0xFF left under a pause, each fail a test [L1]
- [ ] 1.3 `senior-dev`, `evse-core`: 0xFF from Nova counts as asleep in `run_state.rs` (a wake by the controller, the off time, the external stop given back), the first reading after a start (D4), the status (D5). Check: one test per scenario; random tests with a crash of Nova in the 5 s [L1]
- [ ] 1.4 `senior-dev`: with the option off, the frames are the same as before the change, on random inputs. Check: passes at default size [L1]
- [ ] 1.5 One review of group 1 by a read-only `senior-dev`, and the `safety-reviewer`. Check: no open finding

## 2. Around it

- [ ] 2.1 `rust-dev`, `config` and `api`: the entry of the system record, `GET` and `PUT installer/wake` on the page Vehicle, `system_digest`, `api/openapi.yaml`. Check: `cargo test -p config -p api`, access tests included; a record of an earlier image loads with the option off [L1]
- [ ] 2.2 `esp-firmware-dev`: the glue. Check: `firmware/esp32/build.sh release esp32` and `test esp32s3`, `NOVA_LINT=1`; image size recorded here [L1]
- [ ] 2.3 `web-ui-dev`: the switch on the Vehicle page and the guide "vehicle", both languages. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` recorded here (under 400 B expected; what is left under 131,072 B after `m4-controller-display` recorded too); texts read by the owner [L1]
- [ ] 2.4 `rust-dev`, `tests/l2`: pause and resume with a vehicle; a pause during the 5 s; Nova restarted during the 5 s, then a resume; option off. Check: pass in the emulated chain [L2]

## 3. End

- [ ] 3.1 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]

## 4. Hardware

- [ ] 4.1 Coordinator, on the test charger without a vehicle: the option stored, kept after a restart, protected like the page; a pause and a resume send no `$FD`. Then, during a user pause, on the console: `$FD`, `$GS` (ff), `$G0` (2), `$SC 6 V`, `$GC` (6 A), 60 s later `$FS`, `$GS` (fe). A resume puts everything back. Check: answers noted here [L3]
- [ ] 4.2 **Owner or the tester of 0.1**, with that vehicle: a pause as long as the one that failed, then a resume by Nova with the option on. Check: the charge starts by itself; one relay click at the pause, one at the start; the 5 s confirmed or corrected (F14) [L3]
