# Tasks

Starts once `m3-mqtt-discovery` is merged into `main`. One code review and one safety review of the whole diff, after group 4. Tests at their default size. The code can be merged before group 7; no unit receives the resulting firmware before the transition image has converted its storage (design D5, D6).

## 1. Before the code

- [x] 1.1 `safety-reviewer` checks D2 to D5 and the failure table. Verify: every blocking finding is resolved in the artifacts.
- [ ] 1.2 Note the revision that still reads the old formats (the base of `nvs-transition`), the size of `release esp32` and its static memory. With that revision, `nova-nvs` writes the old-format image of task 6.1, committed as a test file (L2 fixture secrets only).

## 2. Schema and codec [L1]

- [ ] 2.1 `schema.rs`: one flat declaration per record, with units. Remove `dto.rs`. Verify: the payload of each kind equals its golden file of the newest earlier layout (I1).
- [ ] 2.2 `record.rs`: version 0x80, the fixed part then the entries, one encoder and one decoder per kind. The entry macro and its ascending-number assertion. Verify, with two test schemas that differ by one entry: absent, unknown, default not written; number 0, repeated or out of order, wrong length, bytes left over and invalid value make the record unreadable; an unknown entry is dropped on write; an entry that cannot be encoded is left out of a user write. In `schema.rs`, the rules of D2 with an example, the "if dropped" text of each entry, and the test of the allowed entries of the installer, credentials and access-point records.
- [ ] 2.3 Verify that a malformed credentials entry gives recovery and an installer record of version 0x81 a closed gate. Verify the largest record of every kind (I3), and the MQTT record at 560, 563 and 658 B: stored, refused by 3, refused by 98, the entries counted.

## 3. Manager and old storage [L1]

- [ ] 3.1 `manager.rs`, `formats.rs`: one version, the choice by value removed; `ROLLBACK_SAFE` with (kind, 0x80) and its assertion on the user and installer records (D4). Verify: Off, a schedule, a session limit and a three-phase count stored before the mark; Off never waits (I4); no record rewritten by a start or by the mark (I6); nothing of the MQTT kind before the mark.
- [ ] 3.2 Limits over an unreadable installer record before the mark: explicit refusal (D4). `phases_defaulted` only for an unreadable record, and not stored. Verify in `config` and `api`; correct the texts and examples of `api/openapi.yaml`.
- [ ] 3.3 A function of `config` that recognises storage not converted (D5), used by `storage.rs` after the load to make the map read-only. Verify: versions 0x01 and 0x7F alone; mixed with one 0x80 record, where only the earlier record is unreadable; a damaged record, a wrong key, a record of 0x81, a blank map; and, on storage not converted, a `RamFlash` map left byte-identical, and an Off applied and reported as not saved.

## 4. Robustness and host tool [L1]

- [ ] 4.1 Extend the existing property test on arbitrary bytes with valid-CRC entries, default size (I2). The existing power-cut tests of `nvs-map` run unchanged.
- [ ] 4.2 `nova-nvs`: the new format only; `--installer-max-ma` without `--phases` is an error. Verify: provision then inspect, without any value printed. Correct its README, its tests, and the L2 tests that call it without `--phases` or expect `phases_defaulted`.

## 5. Transition image, branch `nvs-transition`

- [ ] 5.1 `safety-reviewer` checks D6. Verify: every blocking finding is resolved.
- [ ] 5.2 [L1] In `config`: 0x80 read as the newest old layout, `to_baseline`, the order and the stop. Verify: every old golden file converts to a record of the same values, and those of the newest layout to the 0x80 golden files of 2.1, byte for byte; a version-1 installer record, an MQTT record of 560 B in version 4 and an unreadable record are refused; on `RamFlash`, from a mix of versions, a cut at every write of the whole conversion, then a restart, keeps every value and ends converted (I7); an Off and a lower maximum between two conversions.
- [ ] 5.3 In the firmware: the conversion step of the `config` task, the write rule, the warning code. Verify: builds of `release esp32` and `test esp32s3` under their gates; one safety review of the patch.
- [ ] 5.4 [L2], one run on `esp32s3`: old-format storage under the unpatched revision, update to the transition image, restart at its first "converted" log line, wait for the end of the warning, update to the new firmware. Verify: settings, energy and login equal at the start and at the end, both images marked. The run stays on the branch.

## 6. Emulator and wrap-up

- [ ] 6.1 [L2] `test_image_validity.py`: a trial image over the old-format storage. Verify: no charge possible, not marked after 30 s, `nvs` byte-identical, and the previous slot starts after a restart. In the same run or on its access point, a login and a first PIN are refused.
- [ ] 6.2 [L2] `test_ota_rollback.py`, in the existing crash scenario: Off with a schedule and a session limit during the trial. Verify: the previous image starts Off with all of it, and no warning about lost settings.
- [ ] 6.3 Size of `release esp32` and `test esp32s3`, static memory against 1.2 (limits in the design, Risks).
- [ ] 6.4 `tools/check.sh` once before the merge. `README.md` and the specs at the archive, after the archive of `m3-mqtt-discovery`.

## 7. The two devices [L3], with the owner

By OTA, in the session of the hardware checks of `m3-mqtt-discovery`, which can be made on the transition image. Never the production unit. No flash over USB is planned; before any, the row "Flash a board" of `AGENTS.md`, which still names group 6, must be corrected with the owner.

- [ ] 7.1 Test board: steps 1 to 4 of D6. Verify after a restart: login, limits and phase count, Wi-Fi, MQTT, schedule, energy, Off.
- [ ] 7.2 Test charger, only after 7.1 passes: the same.
