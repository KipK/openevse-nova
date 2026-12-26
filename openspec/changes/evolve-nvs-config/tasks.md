# Tasks

Starts once `m3-mqtt-discovery` is merged into `main`. One code review and one safety review of the whole diff, after group 4. Tests at their default size. The code can be merged before group 7; no unit receives the resulting firmware before the transition image has converted its storage (design D5, D6).

## 1. Before the code

- [x] 1.1 `safety-reviewer` checks D2 to D5 and the failure table. Verify: every blocking finding is resolved in the artifacts.
- [x] 1.2 Note the revision that still reads the old formats (the base of `nvs-transition`), the size of `release esp32` and its static memory. With that revision, `nova-nvs` writes the old-format image of task 6.1, committed as a test file (L2 fixture secrets only).

## 2. Schema and codec [L1]

- [x] 2.1 `schema.rs`: one flat declaration per record, with units. Remove `dto.rs`. Verify: the payload of each kind equals its golden file of the newest earlier layout (I1).
- [x] 2.2 `record.rs`: version 0x80, the fixed part then the entries, one encoder and one decoder per kind. The entry macro and its ascending-number assertion. Verify, with two test schemas that differ by one entry: absent, unknown, default not written; number 0, repeated or out of order, wrong length, bytes left over and invalid value make the record unreadable; an unknown entry is dropped on write; an entry that cannot be encoded is left out of a user write. In `schema.rs`, the rules of D2 with an example, the "if dropped" text of each entry, and the test of the allowed entries of the installer, credentials and access-point records.
- [x] 2.3 Verify that a malformed credentials entry gives recovery and an installer record of version 0x81 a closed gate. Verify the largest record of every kind (I3), and the MQTT record at 560, 563 and 658 B: stored, refused by 3, refused by 98, the entries counted.

## 3. Manager and old storage [L1]

- [x] 3.1 `manager.rs`, `formats.rs`: one version, the choice by value removed; `ROLLBACK_SAFE` with (kind, 0x80) and its assertion on the user and installer records (D4). Verify: Off, a schedule, a session limit and a three-phase count stored before the mark; Off never waits (I4); no record rewritten by a start or by the mark (I6); nothing of the MQTT kind before the mark.
- [x] 3.2 Limits over an unreadable installer record before the mark: explicit refusal (D4). `phases_defaulted` only for an unreadable record, and not stored. Verify in `config` and `api`; correct the texts and examples of `api/openapi.yaml`.
- [x] 3.3 A function of `config` that recognises storage not converted (D5), used by `storage.rs` after the load to make the map read-only. Verify: versions 0x01 and 0x7F alone; mixed with one 0x80 record, where only the earlier record is unreadable; a damaged record, a wrong key, a record of 0x81, a blank map; and, on storage not converted, a `RamFlash` map left byte-identical, and an Off applied and reported as not saved.

## 4. Robustness and host tool [L1]

- [x] 4.1 Extend the existing property test on arbitrary bytes with valid-CRC entries, default size (I2). The existing power-cut tests of `nvs-map` run unchanged.
- [x] 4.2 `nova-nvs`: the new format only; `--installer-max-ma` without `--phases` is an error. Verify: provision then inspect, without any value printed. Correct its README, its tests, and the L2 tests that call it without `--phases` or expect `phases_defaulted`.

## 5. Transition image, branch `nvs-transition`

- [x] 5.1 `safety-reviewer` checks D6. Verify: every blocking finding is resolved in the artifacts.
- [x] 5.2 [L1] In `config`: 0x80 read as the newest old layout with its entries skipped, `to_baseline`, the check of all records, the order, the warnings from the envelopes, and one function that decides check, convert or nothing from the start (entry state, reset cause, RTC word). Verify:
  - every old golden file converts to a record of the same values; those of the newest layout to the 0x80 golden files of 2.1, byte for byte, an invalid host list included;
  - a version-1 installer record, an MQTT record of 560 B in version 4, and a valid CRC that does not decode: nothing at all is written; a damaged record is skipped;
  - the decision for every kind of start (I8), a word of any other value and a reset cause other than 3 included; no restart asked for when a check fails or nothing is left;
  - on `RamFlash`, from a mix of versions, with and without an installer record: a cut or an error at every write, then a new conversion, keeps every value and ends converted (I7);
  - on a partly converted storage, before the mark, each kind written: 0x80 stays 0x80, old stays old, an Off and a lower maximum included;
  - converted storage without energy, MQTT and access-point records, then each stored for the first time: 0x80;
  - a record that `to_baseline` refuses: `false`, and nothing written.
- [x] 5.3 In the firmware: the entry state returned by `self_mark_at_boot`, the RTC word and the flag of the restart route (`build.sh` then expects 16 B, on the branch only), the step after the load and its final restart, the hand-over note written back, the write rule, test hooks included, the three warning codes with their English and French texts and `api/openapi.yaml`. Verify: builds of `release esp32` and `test esp32s3` under their gates; one safety review of the patch, before any device.
- [x] 5.4 [L2], one run on `esp32s3`, from old-format storage under the unpatched revision. Verify, in this order:
  - transition image with `--fail-boot`: the previous image comes back, `nvs` unchanged by the check;
  - transition image: confirmed, warning up; after a panic (test hook), still nothing converted;
  - requested restart, power cut at the first "converted" log line: the next start converts nothing and answers;
  - requested restart with the controller put to sleep by Nova: the state is the same after it, not paused externally; it ends converted, the warning is gone, the time added is noted;
  - new firmware: confirmed. Settings, energy and login equal at the start and at the end.

  The run stays on the branch.

## 6. Emulator and wrap-up

- [x] 6.1 [L2] `test_image_validity.py`: a trial image over the old-format storage. Verify: no charge possible, not marked after 30 s, `nvs` byte-identical, and the previous slot starts after a restart. In the same run or on its access point, a login and a first PIN are refused.
- [x] 6.2 [L2] `test_ota_rollback.py`, in the existing power-cut scenario (same return to the previous image; an Off in the crash one would change what it checks about the hand-over note): Off with a schedule and a session limit during the trial. Verify: the previous image starts Off with all of it, and no warning about lost settings.
- [x] 6.3 Size of `release esp32` and `test esp32s3`, static memory against 1.2 (limits in the design, Risks).
- [x] 6.4 `tools/check.sh` once before the merge. `README.md` and the specs at the archive, after the archive of `m3-mqtt-discovery`.

## 7. The two devices [L3]

Owner decision of 2026-12-25, given to the main session: it installs the transition image, then the new firmware, by OTA, and restarts the devices when needed, without a confirmation at each step. This covers only the test board and the test charger, and only this conversion. Never a production unit. Sub-agents do not flash. No flash over USB is planned; before any, the row "Flash a board" of `AGENTS.md`, which still names group 6, must be corrected with the owner.

Before each device:
- the L2 run of 5.4 and the safety review of 5.3 passed;
- `device_id` of `/api/v1/info`, the factory MAC, is that of the expected device;
- no vehicle connected or charging, read again just before each update and each restart;
- the settings that the API reads, the energy total and the charger state are saved in `.local/backups/`. The API gives no password: these are checked by use (login, Wi-Fi, MQTT connected).

After each step of D6, the settings, the energy total and the charger state are compared with the saved ones. A change made to lift a named blocker is noted in the saved copy. Any other difference stops the sequence, before the next step and the next device. All the restarts go over the network. If a device needs its power cut (D5) or USB, the main session stops and asks the owner.

If the unit does not answer on its address, by name or by IP, within 5 min of a restart, the main session stops, asks the owner to look for the unit's own access point, and orders no power cut before that. Do not start 7.2.

- [x] 7.1 Test board: steps 1 to 4 of D6. Verify after a last restart: login, limits and phase count, Wi-Fi, MQTT, schedule, energy, Off.
  Agent run of 2026-12-26, over the network, transition build 05cef77 then final build 0c9d720 (confirmed by the owner the same day): settings, energy total and charger state equal after each step, PIN login accepted, the three warnings gone after the conversion, a second update to the final build accepted. A limit changed about 10 s before a restart came back to its old value: the store delay of 30 s, not the conversion; kept when repeated after 40 s. MQTT is not configured on this board, so its connection was not checked. The owner then cut its power after a change of Off, the limit and one MQTT field: all three kept, 0 differences.
- [x] 7.2 Test charger, only if the board passed every check of 7.1: the same.
  Agent run of 2026-12-26, over the network, from build 553d4aa through 05cef77 to 0c9d720 (confirmed by the owner the same day): only `storage_conversion_pending` was shown, gone after one requested restart. After each step, a last restart included: settings and charger state equal, energy total 534,720 Wh, PIN login accepted, MQTT connected, load shedding with live readings. For 60 s after a restart the state reads `paused` by a gate: the minimum pause, not a difference.
- [x] 7.3 Owner: the check in their Home Assistant, and the L3 result they confirm. The hardware checks of `m3-mqtt-discovery` can be made in the same session.
  Confirmed by the owner on 2026-12-26: their Home Assistant works with the new storage, every setting found again on both devices.
