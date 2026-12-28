Base: after `m3-controller-health` (fault names) and `m3-restart-without-button` (version `D9.0.0.legacy` read as generation 9).

**Built together with `m3-settings-by-subject` (S) and `m3-controller-installer-tools` (T), on one branch.** Each change keeps its own tasks and its own commits, so that it can ship and be archived alone, in the order below.

| Step | Tasks | Commits |
|---|---|---|
| 1 | gates of the three changes, one safety review | texts |
| 2 | T 1.1 to 1.3, then 1.1 here (done) | one per change |
| 3 | group 2 here, with its review | this change |
| 4 | S groups 1 to 4, with their reviews: the pages, the grant by command, the size limit | S |
| 5 | T 1.4 and group 2, with its review of that diff only | T |
| 6 | S group 5: the new pages | S |
| 7 | group 3 here (3.1, 3.2, 3.4), then T 3.1 and 3.5 | one commit: the same slot, resource code and firmware path carry both |
| 8 | 4.1 here, then T 3.2, 3.3 and 3.6 in the same component; guides of both | one per change, one review |
| 9 | 3.3 here and T 3.4, then the ends of the three | `tools/check.sh` once on the final tree, and once before if S goes to `main` first |

Steps 4 and 5 touch different crates, except `auth.rs`, and can change places. **Archive in this order: this change, S, T.** The three modify "Installer controller commands need an installer grant" of `api-auth`, each from the text of the one before, and T modifies requirements that this change adds.

## 0. Gate

- [x] 0.1 Fresh design review by an `architect` (done 2026-12-27, findings applied here), then the `safety-reviewer`, D7 in particular (done 2026-12-27, findings applied here). Check: no open high or medium finding

## 1. Relay

- [x] 1.1 `nova-rapi-relay`: `$FF P` on a v9 model and its refusal, cable ratings in `$GC`, faults 0x0F and 0x10. A short circuit at start (F7): `$FS` shows 0xFE, `$FE` shows 0x00, `$FF P 0` ends it. Check: relay tests [L1]

## 2. Link and core

- [x] 2.1 `rapi`: `SetCableDetection` and its encoding with a grant. Check: golden frames `$FF P 0` and `$FF P 1`, expired grant refused; the normal interface no longer encodes `$FF P` [L1]
- [x] 2.2 `rapi`: the presence rule on `Snapshot`, used by `evse-core` from there (D2), not changed. Check: the existing presence tests pass unchanged [L1]
- [x] 2.3 `rapi`: `Link::submit_installer`, checks at send time on the answer to a new `$GS`, boot lock included, write right after it, single send, 3000 ms window (D2). Tests first, from the scenarios. Check: `cargo test -p rapi`; each of these versions fails a test: one that retries, one that checks only at submission, one that accepts an older reading, one that writes after another frame without a new `$GS`, one that ignores the boot lock [L1]
- [x] 2.4 `rapi`: the resync entry of D3. Check: no poll between the write and `$GV`; a boot lock shown again is a reboot; the heartbeat stays available until `$GY`; an energy and a console request in progress end as on a link down. With `evse-core`: a plug-in while asleep during the resync leaves no stop at the charger; a resume decided just before is not lost; a wake first read after the resync does not end a pause of the user; an unseen reboot with the boot lock off gets the current and the run state again [L1]
- [x] 2.5 `rapi`: the fault exception (D7). Check: one test per state 0x0F, 0x00, and 0xFE with the boot lock shown, with the flag clear and set, on and off; every other fault state refused, 0x10 included [L1]
- [x] 2.6 `link_invariants`: installer commands join the random operations. Check: random tests pass at default size [L1]
- [x] 2.7 `evse-core`: pass-through and outcome. Check: `cargo test -p evse-core` [L1]
- [x] 2.8 Review of group 2 by a read-only `senior-dev` and the `safety-reviewer`. Check: no open finding

## 3. API and firmware

- [x] 3.1 `api`: resource (D8), on a route without a page in the table of S, so always with a session, strict body, error codes, `api/openapi.yaml`. Check: contract tests, one per refusal [L1]
- [x] 3.2 Firmware: request and answer between the two cores, on the model of `ENERGY_READ` (D9), checked again by core 1, with the six requirements at the end of D9. Check: host tests of the late request and of each hold; release build, clippy; image size and main stack recorded [L1]
  Recorded 2026-12-27, with the resources and the restart of `m3-controller-installer-tools` (one build): `release esp32` 1,265,648 → 1,278,416 B (headroom 144,448), `test esp32s3` 1,331,712 → 1,343,824 B; main stack 35,648 → 35,472 B (esp32), 90,776 → 90,568 B (esp32s3); HTTP pools +8 B per connection; stack frame of `Api::answer` 3,200 → 3,280 B.
- [x] 3.4 Random test of the charger with installer commands, in `api`, which alone can make a grant: pause of the user, stop at the charger, minimum off time and load limits hold across the resync. Check: passes at default size; a version that sets `in_cut` in the installer resync fails it [L1]
- [x] 3.3 (2026-12-27: `test_controller_settings.py` 13 passed, `test_controller_faults.py` 7 passed) Scenarios: on and off, 20 A cable, no rating, lost reply, vehicle connected, controller without the command, off after a short circuit at start (0x0F, then 0xFE after Nova's `$FS`). Check: pass in the emulated chain [L2]

## 4. Web UI and documentation

- [x] 4.1 After group 5 of S: the cable detection on Electrical installation, texts in both languages. One table of rows and one confirmation block, which the other change extends. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` reported for this row alone [L1]
  Recorded 2026-12-27: +2,010 B for this row, the table, the confirmation and the reading and writing included.
- [x] 4.2 Guides in English and French: when to turn it on, what "cable" means as a limit. Check: read by the owner. Done: accepted by the owner on 2026-12-28

## 5. End

- [x] 5.1 (2026-12-27, every area passed) Code review and `safety-reviewer` on the diff. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]

## 6. Hardware

- [x] 6.1 Test charger, no vehicle: on, then a controller restart, then off. Check: `$GE` on the console shows flag 0x0040 each time, the value survives the restart, and the controller reaches state 0x01 in mode Normal with the option on (0xFE could hide a failed start) [L3]. Done 2026-12-28 on `D9.0.0.legacy`, through the API and the console: 0x0040 set, still set after the restart, state 0x01 in Normal, then cleared
- [x] 6.2 Moved to `v1-real-charger-validation` 2.6. With the owner, a vehicle and a removable cable of known rating: the cap `cable` shows the rating and the charge stays under it. Note the current shown in the first 5 s after plug-in [L3]
  This task holds back neither the other change nor the archive: if no vehicle is available by then, it goes to `v1-real-charger-validation`, task 2.6 (PP cable cap).
