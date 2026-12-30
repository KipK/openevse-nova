# Tasks

## 0. Before the implementation

- [ ] 0.1 [L1] Measure the UI size on main (`tools/ui-size.sh`) and the bytes left. Record them here.
- [ ] 0.2 Design review by a fresh `architect`, then `safety-reviewer`. Record the resolutions here and close the blocking findings.

  Architect, 2026-12-30: go with changes, the restore from the page is kept.
  1. Size, about 1,300 B left: measured with the real page (0.1, 1.3) before any review of the code. If it does not fit, the owner chooses.
  2. A file without its circuit is refused: written in D3 and in the delta, with a scenario.
  3. A lock removes the page and its message, and ends the restore for good: written in D4, scenario added. The guides say to choose the file again.
  4. The order protects only when load shedding is turned on or off: D4 corrected, scenario added.
  5. The whole order is in D4, and the scenario of a refusal follows it.
  6. The permanent limit is a command that needs the controller link: in the facts and the risks, sent last among the sections that do not turn load shedding off.
  7. I3 speaks of the last state received.
  8. Facts corrected: read-only storage, unconfirmed image, vehicle record without a warning. No code for them.
  9. Only top-level fields are checked in the page. The charger refuses the others.
  10. Phone: the file is kept and the comparison can be asked again.

## 1. The page

- [ ] 1.1 [L1] `web-ui/src/lib/backup.ts`: the table of sections, the file, the checks of D3 and the comparison, without any component. Tests: round trip, sentinel secrets and live values left out (I2), missing and unknown fields, version, circuit, hostile strings.
- [ ] 1.2 [L1] `Backup.svelte` on Access: download, list, warnings, confirmation, restore. Tests: each scenario of the delta, with the requests seen by the fake unit (I1, I3, I4).
- [ ] 1.3 [L1] The texts in English and French. Check: `npm run check`, `npm test`, `npm run build`, `tools/ui-size.sh origin/main` recorded here, under 131,072 B.
- [ ] 1.4 [L1] Browser test (`npm run test:e2e -- --project=chromium`): the file is downloaded, changed, chosen and restored, phone width, both languages, no accessibility fault. A picture for the owner.

## 2. Guides and reviews

- [ ] 2.1 The guides in both languages: what the file holds and does not, replacing a board, what to do after a stop, check the measurements before leaving Off. Check: `npm run check` (links and help).
- [ ] 2.2 One code review by an agent that did not write the page, and one safety review of the diff. Close the high findings. Map I1 to I4 to their tests here.
- [ ] 2.3 [L1] `tools/check.sh` on the merged tree, with the size of `release esp32` recorded here.

## 3. Owner checks

- [ ] 3.1 [L3] On the test charger, in Off: download, change a schedule and a light setting, restore, and read them back. The login, the broker and the badges are unchanged.
