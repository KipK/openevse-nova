# Tasks

## 1. Before the code

- [x] 1.1 Design review by an agent that did not write this change: coherence with `session-limits`, `vehicle-data` and the scenarios of `web-ui`, missing states. Check: no open finding, corrections in these files

## 2. Web UI

- [x] 2.1 `progress()` and `scene()` in `lib/charge.ts` (D1 to D4). Check: a table test covers every scenario of the new requirements, and every state fixture of the contract gives an icon [L1]
- [x] 2.2 Six icons in `Icon.svelte`, `--limerest` and its pair (D5, D6). Check: `npm run check`, contrast included [L1]
- [x] 2.3 The status block in `Charge.svelte`: fill, dashed line, icon, colours; the drawing of the cable and its styles removed (D7). Check: component tests of the gauge with a battery, an energy limit, nothing to follow, unplugged and link down [L1]
- [x] 2.4 Neutral block of the allowed maximum (D8): `lib/health.ts`, its tests and `scenario_cable_limit_below_the_user_limit`. Check: component tests [L1]
- [x] 2.5 Browser tests: `scenario_reduced_motion` without the drawing; the new cases (100 % limit, battery and limits, "connecting") in the no-scroll matrix; contrast of the text over the full part, the empty part and the icon, in both themes and every colour. Check: Chromium e2e [L1]

## 3. Whole

- [x] 3.1 The Charge e2e in Firefox and WebKit. Check: all pass [L1]
- [x] 3.2 Build the committed assets. Check: `tools/ui-size.sh origin/main` reported here, about +400 B expected. Result: +608 B, 116224 B of 118,784 B; the rest over the mockup is the corrections of the design review and D11
- [x] 3.3 New pictures `docs/images/charge-light.png` and `charge-dark.png`, and any picture or text of the guides that shows the old block. Check: links of the README and the guides, read in both languages
- [x] 3.4 One code review by an agent that did not write the code, then `tools/check.sh`. Check: no open finding, every job passes [L1, L2]. Done: code review, no finding above low, corrected; `tools/check.sh soak host ui help` passes [L1]. The `firmware` and `l2` jobs passed with the gauge in the image in the full `tools/check.sh` of 829f405d (2026-12-27); no run of their own (owner, 2026-12-27)

## 4. Hardware (owner)

- [x] 4.1 On the test charger, light and dark, phone and computer: unplugged, mode Off, waiting for the sun or the schedule. Check: owner's report [L3] **Moved, not run: `v1-real-charger-validation` 3.3 (owner, 2026-12-27)**

## Workflow follow-up

- Archive with `README.md` updated in the same commit: roadmap line, size if it is given there.
- With a real car (`v1-real-charger-validation`): the gauge during a charge, its dashed line, and the stop at the limit.
