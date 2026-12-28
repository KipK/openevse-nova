# Tasks

## 0. Before the code

- [x] 0.1 One design review by a fresh `architect` and one by `safety-reviewer`: order of the writes, power cuts, factory reset, restart, erase of a partition that holds other data. Check: no open high finding. Done 2026-12-28: architect 2 high and 8 medium, safety-reviewer 1 high and 6 medium, all applied; no decision of the owner changed

## 1. The list and its storage

- [x] 1.1 `evse-core`: `Meter::observe` returns the session it closes, and the meter keeps the start of the open one (clock set before, after, never, moved back; kept by a reset and an import; unknown for a session restored without one). One snapshot that closes two sessions returns the older one. Check: tests from the scenarios of "Closed sessions enter the history" and "A session has the date of its plug-in", meter totals unchanged [L1]. Done 2026-12-28: 12 scenario tests, and a property test that the clock changes only the dates
- [x] 1.2 `config`: optional entry 1 of the energy record, `session_started_at_s`; a date alone never makes a save due. Check: earlier record, record of a newer image, longest record, known entries of the random-entries test [L1]. Done 2026-12-28: the largest energy record goes from 33 to 41 B, of 128, and with it the bounds of the wear test of `nova-nvs` (0.0118 to 0.0138 erase per store at that size; a real one is 29 B: 0.0109)
- [x] 1.3 `config`: the list of 50, the 100 Wh minimum, the rows due once a meter record built after the close is stored, the history step last in the order, its place in the factory reset (3 tries per sector), the permission of the restart and its 1400 ms. Check: 99 and 100 Wh, 51 sessions, two closes in 60 s, failed save, no row due before the save; import and reset staged before and after a close, with a power cut after each store: never two rows, never a row left waiting; Off before a waiting row; Off at the start of a row with 1400 ms left is stored in time at the slowest durations; the meter flush goes before the rows; when no row may start (failed row, no partition, before the image mark, too little time), `poll_write` gives nothing and `next_deadline_ms` is not in the past; reset order, failed history erase with a restart waiting and `reset_stalled` never set, nothing listed during the reset; the same meter saves at the same times with and without the history [L1]. Done 2026-12-28: 31 tests in `config`, 6 in `api`, two of them property tests (never two rows and none left waiting; same meter saves with and without the history). `ConfigManager` grows by 696 B on a 32-bit target, 600 of them for the rows
- [x] 1.4 `nvs-map`: the place of the two sectors, with the checks of `find_scratch_sector` shared and no longer for tests only. Check: both partition tables, missing, short (under 3 sectors), overlapping either sector and out-of-flash partitions; never the sector of the churn hook [L1]. Done 2026-12-28: `find_history_sectors` gives a `HistoryArea`, the checks are shared in `find_in_spiffs`, 5 tests, one of them a property test
- [x] 1.5 `nvs-map`: format of a row, read at boot, append, change of sector, one flash call per step, refused outside the two sectors. Check: offsets just before and just after the two sectors; read error at boot; 300 rows against a reference list with a power cut at every flash word of a write and at every erase, the sector being erased left as old rows, blank or random bytes; a write that landed but was reported failed, then retried; damaged rows, foreign data, blank flash; the 50 newest rows never in the erased sector while at most 78 slots of the other are spent [L1]. Done 2026-12-28: `HistoryScan` and `HistoryStore` in `history.rs`, 16 tests on `RamFlash`, one of them a property test, and the range check in the module; 6 hand mutations all caught
- [x] 1.6 Firmware: read at boot after the self-mark and before `open`, in the same heap buffer; one history step (`OP_IN_FLIGHT` and `OPS_RUN`, not `LAST_OP_MS`), then back to the latest snapshot and every operation due; the restart condition; the reset steps; `flash_erases.other` now counts these erases (`openapi.yaml`, the churn test). Check: `firmware/esp32/build.sh release esp32` and `test esp32s3`, sizes and static RAM recorded here [L1]. Done 2026-12-28, against 6517f5ab (the whole change so far): `release esp32` 1,304,688 to 1,313,552 B (+8,864, headroom 109,312 of 1,422,864), `.data` + `.bss` +800 B, main stack 34,816 to 34,016 B (1,248 over the 32 KB floor, `MAIN_BYTES` unchanged); `test esp32s3` 1,366,704 to 1,375,520 B (headroom 197,344), static +800 B, stack 89,864 to 89,064 B; `test esp32` 1,338,288 to 1,346,688 B, stack 34,752 to 33,952 B. Lint clean; the `test esp32s3` image boots in esp-emu (main stack high-water 18,220 B at boot, 18,156 before), no history step seen there yet (task 3.1) [L2 boot only]
- [ ] 1.7 Review of the group: `senior-dev` (read-only) and `safety-reviewer`. Check: no open high finding

## 2. API, page and guides

- [x] 2.1 `GET /api/v1/history` in `api`, `api/openapi.yaml` and the route tables. Check: the scenarios of `local-api`, the largest answer in `STATE_BUF` [L1]. Done 2026-12-28: the five scenarios, largest answer 1,700 B of 3,344; `release esp32` 1,314,304 B (+752, headroom 108,560)
- [x] 2.2 The History tab in English and French. Check: `npm run check`, `npm test`, Chromium at 320 px in both languages and themes, `tools/ui-size.sh origin/main` recorded here, 900 B at most [L1]. Done 2026-12-28: `History.svelte`, the six scenarios in `test/history.test.ts`, `e2e/history.spec.ts` at 320 px in both languages and themes (156 Chromium tests pass); UI +607 B of gzip against `origin/main`, 2,328 B left; a failed read shows `auth.failed`
- [x] 2.3 Both user guides: what is listed, the 0.1 kWh minimum, time without the pauses, unknown date, what a power cut can lose, who on the network can read it, and that only the factory reset clears it. Check: `npm test` with the help files [L1]. Done 2026-12-28: a History section in both user guides, and the factory reset of the installation guides now names the history; no help "?" (the Charge and History headings have none)
- [ ] 2.4 Code review of the group. Check: no open finding

## 3. Emulator

- [ ] 3.1 One test file: a session listed after the unplug, kept over a restart in the middle of a charge, one 10 s after the unplug and a later one, a power cut just after the unplug, an Off while rows wait, an update, a factory reset. Check: the file passes [L2]
- [ ] 3.2 `tools/check.sh` on the merged tree. Check: every job passes [L1, L2]

## 4. Hardware, without a vehicle

- [ ] 4.1 Dev board with a simulated car: three sessions, one under 100 Wh; a restart during one; the power cut during a charge and just after an unplug. Check: the list and the dates, result noted here [L3]
- [ ] 4.2 Test charger: update, empty tab, settings and free memory as before (72 KiB at least). Check: result noted here [L3]

## 5. End

- [ ] 5.1 Add to `v1-real-charger-validation`: a real charge with a pause compared with the Charge screen before the unplug, and a session with a restart of Nova in the middle. Check: the items are in that change
- [ ] 5.2 Archive with `README.md` in the same commit (roadmap line "Session history")
