# Tasks

## 0. Before the implementation

- [x] 0.1 [L1] Measure the UI size on main (`tools/ui-size.sh`) and the bytes left. Record them here.

  2026-12-30, on d8a34fd9: 129,828 B, 1,244 B left.
- [x] 0.2 Design review by a fresh `architect`, then `safety-reviewer`. Record the resolutions here and close the blocking findings.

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
  10. Phone: the comparison says that it failed, and the file can be chosen again.

  Safety, 2026-12-30: go with changes, no path above the limits of the installation found.
  1. "The charger stays in Off" was not checked: removed from the page and the guides.
  2. Saving the measurements forgets the received power limit: in the risks and in both guides.
  3. The shared delay reached load shedding before it was turned off: the delay in use is now kept until then (D4), with a test.
  4. Tests added: exact reads (I2), refused sections, lost stream and mode changed during the last section (I3), double confirmation (I4), lock before and during, permanent limit without the controller.
  5. The voltage in use is the old one until a restart: in the risks and in both guides.
  6. Self-check below, row for a restart in the risks.

## 1. The page

- [x] 1.1 [L1] `web-ui/src/lib/backup.ts`: the table of sections, the file, the checks of D3 and the comparison, without any component. Tests: round trip, sentinel secrets and live values left out (I2), missing and unknown fields, version, circuit, hostile strings.
- [x] 1.2 [L1] `Backup.svelte` on Firmware: download, list, warnings, confirmation, restore. Tests: each scenario of the delta, with the requests seen by the fake unit (I1, I3, I4).
- [x] 1.3 [L1] The texts in English and French. Check: `npm run check`, `npm test`, `npm run build`, `tools/ui-size.sh origin/main` recorded here, under 131,072 B.
- [x] 1.4 [L1] Browser test (`npm run test:e2e -- --project=chromium`): the file is downloaded, changed, chosen and restored, phone width, both languages, no accessibility fault. A picture for the owner.

- [x] 1.5 [L1] The build shortens the message keys (D5). Tests: same name in the table and its uses, keys built from parts kept, order of the table kept. The browser tests run on the built page.

  2026-12-30: check without error, 1,339 tests, all pass, after the review fixes. UI 130,849 B, +1,021 B, 223 B left. The browser tests found two faults that the unit tests cannot see: a key that is whole and also the start of a built one lost its text, and the page had no style without the shared form. Both are fixed, the first with a test. The whole Chromium series passes: 183 tests. After the move to the Firmware page: 1,340 tests and 184 Chromium tests pass, UI 131,006 B, +1,178 B, 66 B left.

## Safety self-check (1.1, 1.2)

1. Check then use: the settings are read again after the confirmation, and the mode is checked when each write is queued (a write that waits behind another request may still go, see the risks). The page knows the last state received only (I3); each write is checked and stored whole by the charger.
2. Await points: after each one, `gone` and the mode are checked again before the next write.
3. Cancellation and drop: leaving or locking the page destroys the component and sets `gone`; the write under way ends, no other starts.
4. Partial failure: the sections sent stay, the others are as before; the order of D4 keeps load shedding on.
5. Time and ordering: one request at a time; no clock is compared.
6. Invariants: I1 to I4, mapped to their tests in 2.2.

## 2. Guides and reviews

- [x] 2.1 The guides in both languages: what the file holds and does not, replacing a board, what to do after a stop, check the measurements before leaving Off. Check: `npm run check` (links and help).
- [x] 2.2 One code review by an agent that did not write the page, and one safety review of the diff. Close the high findings. Map I1 to I4 to their tests here.

  Code and safety review, 2026-12-30: no high finding. Fixed: a lost answer is said as unknown (it pointed to settings that the page does not show), the rule of the short keys also keeps a whole name that gets an ending, the file input is emptied at once, two tests that could not fail, four missing tests, two outdated sentences. A write already queued when Off ends: accepted, in the risks.

  | Invariant | Tests (`web-ui/test/backup.test.ts`) |
  |---|---|
  | I1 | "shows the changes and says that load shedding goes off", "shows the list again when the charger changed meanwhile", "forgets the file when locked", "… when the page is left before confirming", "refuses the file when the circuit changed after the list"; `e2e/backup.spec.ts` |
  | I2 | "downloads the settings, and nothing private or live" (exact reads), "refuses the section …", "restores in Off" (exact writes) |
  | I3 | "waits for Off", "stops when the mode changes", "stops when the charger is lost", "stops when the page is left", "stops when the session ends" |
  | I4 | "sends once for two presses", "says that a lost answer is unknown", "stops at a refusal" |

- [x] 2.3 [L1] `tools/check.sh` on the merged tree, with the size of `release esp32` recorded here.

  2026-12-30, on 3a164c62, rebased on main 4509412e: every area passes (soak, host, ui, firmware, help, L2 smokes). `release esp32` 1,398,112 B, gate 1,422,864 B. Two Chromium tests ran out of time beside the host tests, and passed alone. This image is on the dev board and the test charger, settings unchanged by the update.

  2026-12-30, section on the Firmware page, image 12eb2a84 (1,398,272 B): firmware, soak and help pass on 12eb2a84; host, ui and L2 on 3d995a7e, which only adds a lint fix with the same `app.js` and a correction of a random test. The first run had failed on these two.

## 3. Owner checks

- [ ] 3.1 [L3] On the test charger, in Off: download, change a schedule and a light setting, restore, and read them back. The login, the broker and the badges are unchanged.

  2026-12-30, dev board with a simulated controller, image 3a164c62: the owner downloaded, changed a setting and restored it in Off, fine. They asked for the Firmware page instead of Access, and for a clearer sentence when nothing differs. With 12eb2a84 they accepted the new place, the sentence and the unlock button. The owner also installed it on their own charger, from the upstream firmware. Left: the same on the test charger with the new page, and the login, the broker and the badges read back.
