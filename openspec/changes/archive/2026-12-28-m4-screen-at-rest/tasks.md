## 1. Implementation

- [x] 1.1 The setting from the record to the screen: `evse-core`, entry 7 of the system record, `installer/display-text`, `api/openapi.yaml`, the `led` task. Check: tests of the three crates, `firmware/esp32/build.sh release esp32` with its size recorded here [L1] **Done 2026-12-28: tests of the three crates pass, the random-entries test of `config` now knows entry 7; release image 1,304,528 B, +240 B, 118,336 B under the gate [L1].**
- [x] 1.2 The choice on the page and its line in the guides. Check: `npm run check`, `npm test`, `npm run test:e2e -- --project=chromium`, `tools/ui-size.sh origin/main` recorded here [L1] **Done 2026-12-28: check, page tests and the Chromium tests pass; UI 127,998 B, +145 B, 3,074 B under the limit; both guides updated [L1].**
- [x] 1.3 The L2 tests that use the resource send and expect the new field. No run on the emulator for this change (owner, 2026-12-28): the owner checks the screen on the test charger. Check: the files compile **Done 2026-12-28: the three files compile, not run.**

## 2. End

- [x] 2.1 One review of the diff by an agent that did not write it. Check: no open finding **Done 2026-12-28: three findings corrected (test array size, format, join test compares the whole record).**
- [x] 2.2 `tools/check.sh` on the merged tree, without its area `l2`. Check: every other job passes [L1] **Done 2026-12-28: `soak host api ui help` in 678 s and `firmware` in 304 s, all pass [L1].**
- [x] 2.3 On the test charger, through the API: the choice stored, applied and kept after a restart of Nova; the owner looks at the screen past the delay in both cases. Check: results noted here [L3] **2026-12-28 on 192.168.1.147 (`3c659d9`): default true, a body without the field refused with 400, false stored and kept after a restart of Nova, then true again [L3]. The owner tried the choice on the screen and confirmed that it works.**
