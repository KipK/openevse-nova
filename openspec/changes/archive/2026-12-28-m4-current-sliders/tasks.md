## 1. Implementation

- [x] 1.1 The three currents of `InstallerLimits.svelte` and `ControllerRows.svelte` on the shared `amount`, tests from the scenarios. Check: `npm run check`, `npm test`, `npm run build`, `npm run test:e2e -- --project=chromium`, `tools/ui-size.sh origin/main` recorded here [L1] **Done 2026-12-28: check, page tests and build pass, 152 Chromium tests pass; UI 127,853 B, +24 B on main, 3,219 B under the limit [L1].**
- [x] 1.2 Guides in `docs/en` and `docs/fr`: names without "(A)", the setup step, the picture `images/*/setup.png`. Check: `npm test` with the help files [L1] **Done 2026-12-28: both guides and the two setup pictures updated, help tests pass [L1].**

## 2. End

- [x] 2.1 One review of the diff by an agent that did not write it, bounds against `installer_maximum_bounds`. Check: no open finding **Done 2026-12-28: accepted, four LOW findings corrected.**
- [x] 2.2 `tools/check.sh` on the merged tree. Check: every job passes [L1, L2] **Done 2026-12-28: `soak host ui help` in 705 s and `firmware l2` in 565 s, all pass; release image 1,304,288 B, 118,576 B under the gate [L1, L2].**
- [x] 2.3 The page on the test charger, in a browser, without a save: the three currents and their bounds. Check: result noted here [L3] **Done 2026-12-28 on 192.168.1.147 (`3c659d9`, controller D9.0.0.legacy), nothing saved: circuit 16 A from 6 to 80 A, controller 16 A from 6 to 16 A, hardware shown as text (32 A, already set) [L3].**
- [x] 2.4 The circuit goes no higher than the hardware maximum, on the page and in the setup (owner, 2026-12-28). Check: page tests, `tools/check.sh`, the slider on the test charger **Done 2026-12-28: `ui help` in 127 s, `firmware l2` in 446 s, `soak host` in 549 s, all pass; UI 128,137 B, +139 B, 2,935 B under the limit; release image 1,304,656 B, 118,208 B under the gate [L1, L2]. On 192.168.1.147 (`65bda37`) the circuit ends at 32 A, its hardware maximum, nothing saved [L3].**
