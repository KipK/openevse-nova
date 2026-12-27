Base: after `m3-cable-current-detection` and `m3-controller-health`.

**Built together with `m3-cable-current-detection`, on one branch, that change first.** Each change keeps its own tasks and its own commits, so that the first can ship and be archived alone. The order of the steps is the table at the top of the other `tasks.md`. This change is archived after the other one, because it modifies requirements that the other adds; the real-vehicle cable test (6.2 there) holds back neither.

## 0. Gate

- [x] 0.1 On the test charger console, read `$GE` and `$GC`: they tell why its maximum is 24 A. Check: result noted in the design (F11) [L3]
- [x] 0.2 Fresh design review by an `architect` (done 2026-12-27, findings applied), then the `safety-reviewer` (done 2026-12-27, findings applied). Second safety review after the owner's decisions of 2026-12-27 (D4, D5, D6, D8, D9), findings applied the same day. Check: no open high or medium finding

## 1. Relay

- [x] 1.1 `nova-rapi-relay`: the boot lock is set at a controller start only if it is enabled then. Today `reboot()` sets it always, so `$FF L 1` would lock at once, which no controller does (F12). Check: `$FF L 1` changes no vflag; after `reboot` the flag 0x4000 is shown until `$SB`; with the lock off it never is [L1]
- [x] 1.2 `nova-rapi-relay`: a controller model with these commands and their effects (F1, F4, F6, F10): a kept maximum per service level, applied by `$SL` and shown in `$GC`, which is constant today; a hardware maximum that is unwritten (80, or 32 as on some 8.2 builds) or written; fault 0x09; a thermal reduction. Check: relay tests [L1]
- [x] 1.3 `nova-rapi-relay`, what the decisions of 2026-12-27 add: starts blocked by a ground (0x07) or stuck relay (0x08) fault, with the same loop as 0x09 (F14); a fault 0x0A without a vehicle; `$GA` and `$SA`, with and without the sign (F20); `$S0`; `$FC`, and a build that refuses it. Check: relay tests [L1]

## 2. Link and core

- [ ] 2.1 `rapi`: commands and frames (D4), `$GA`. Check: golden frames, eight checks in both directions; a test shows that no forbidden body can be produced; normal code no longer encodes `$FF` for a check [L1]
- [ ] 2.2 Controller maximum (D1, D2), with a vehicle plugged in at every step of the resync, and hardware maximum (D11). Check: `cargo test -p rapi -p evse-core`; each of these versions fails a test: one that sends the current only after the resync (reply lost included), one that sends `$FS` in a pause, one that raises a current reduced by heat, one that ends the step on an answer without a current; nothing sent without a verified heartbeat; bounds checked again by core 1 after the installer maximum was lowered [L1]
- [ ] 2.3 Service level (D2, D3): sent only on 0xFE with the boot lock clear and no vehicle flag, the current first, no `$GG` before `$SV`, no false reboot, a real `$AB` still seen. Check: tests of each [L1]
- [ ] 2.4 Checks, boot lock and display type (D4, D8), and the table of D9 in one place, the cable detection included. Check: for each setting, one test per state of the table, with the vehicle flag clear and set, on and off; the diode, ventilation and over-current checks refused in every one of these states; `$FS` then `$FE` after a failed start does not close the way out, except for the stuck relay check, accepted in 0x08 only; the boot lock turned off in 0xFE and refused in 0x00 while it is shown; no reboot reported when the boot lock changes; after the next `$AB` with the lock on, one `$SB`, last [L1]
- [ ] 2.5 Calibration and counters (D6): `$GA` as a poll beside `$GF`, outcome on the first reading after the write. Check: a version that judges on the reading made before the write fails a test; `$GA` refused, then never answered: same sync, same frames of control, link up; the ends of the 16-bit range accepted and refused beyond; a negative offset read back wrong is not reported as done [L1]
- [ ] 2.6 `link_invariants` with every installer command. Check: random tests pass at default size [L1]
- [ ] 2.7 Review of group 2, this change's diff only, by a read-only `senior-dev` and the `safety-reviewer`. Check: no open finding

## 3. API, web UI, scenarios

- [ ] 3.1 `api` and firmware: members of the resource, bounds, confirmations, `api/openapi.yaml`, on the slot of the other change. Check: contract tests, release build, image size and main stack recorded [L1]
- [ ] 3.2 Web UI, after its reorganisation (D10): maximums and service level, with "choose Off first" and the warning before Off is left. Check: `npm run check`, `npm test` [L1]
- [ ] 3.3 Web UI: checks with the sentences of D5, calibration, display, counters, with the rows and the confirmation of 3.2. Check: a test per sentence, the restart asked after the self-test included; same, `tools/ui-size.sh origin/main` reported [L1]
- [ ] 3.4 Scenarios: 24 to 32 A, level 1 to 2 refused in Normal then done in Off, hardware maximum once then no longer offered, GFCI self-test and stuck relay check on, their failure at start, the self-test turned off from 0x09, 0xFE and 0x00, the stuck relay check from 0x08 only, boot lock on then a controller restart, boot lock off at start refused in 0x00 then done in Off, ground check off with its warning, calibration, counters. Check: pass in the emulated chain, after 1.1 to 1.3 [L2]

## 4. Documentation and end

- [ ] 4.1 Guides in English and French, installer part. Check: read by the owner
- [ ] 4.2 Code review and `safety-reviewer` on the diff. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]

## 5. Hardware

- [ ] 5.1 Test charger, no vehicle, with the owner: each setting changed, read on the console and put back; the checks one at a time, all on again at the end except those of 5.2 and 5.3; the service level in Off. The hardware maximum is not written unless the owner asks for it: this controller reads 80 A at level 2 (F11), so the page offers it [L3]
- [ ] 5.2 GFCI self-test of the test charger, off today (`$GE`, 2026-12-27), only with the owner's agreement: turn it on, restart the controller in Normal, without a pause, read `$AB` and `$GS`. Check: state 0x01: it stays on. 0xFE or 0x00 proves nothing (F14). State 0x09, test failed: its ground-fault protection may not work; turn the test off from Nova only if the circuit has its own GFCI, restart the controller, and note why it was off [L3]
- [ ] 5.3 Boot lock of the test charger, off today, only with the owner's agreement: turn it on. Check: nothing changes until a restart; after it, `$GS` shows 0x4000, Nova sends `$SB` once and the charger is ready; it stays on [L3]
- [ ] 5.4 During a charge, the current shown against a clamp meter, then a calibration once unplugged [L3]
