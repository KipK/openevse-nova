# Tasks

Starts once `m3-mqtt-discovery` is merged into `main`. One code review and one safety review of the whole diff, after group 4. Tests at their default size. The code can be merged before group 7; no unit receives the resulting firmware before its storage is converted (design D5).

## 1. Before the code

- [ ] 1.1 `safety-reviewer` checks D2 to D5 and the failure table. Verify: every blocking finding is resolved in the artifacts.
- [ ] 1.2 Note the revision that still reads the old formats (for D6), the size of `release esp32` and its static memory. With that revision, `nova-nvs` writes the old-format image of task 6.1, committed as a test file (L2 fixture secrets only).

## 2. Schema and codec [L1]

- [ ] 2.1 `schema.rs`: one flat declaration per record, with units. Remove `dto.rs`. Verify: the payload of each kind equals its golden file of the newest earlier layout (I1).
- [ ] 2.2 `record.rs`: version 0x80, the fixed part then the entries, one encoder and one decoder per kind. The entry macro and its ascending-number assertion. Verify, with two test schemas that differ by one entry: absent, unknown, default not written; number 0, repeated or out of order, wrong length, bytes left over and invalid value make the record unreadable.
- [ ] 2.3 Verify the largest record of every kind (I3), and the MQTT record at 560, 563 and 658 B: stored, refused by 3, refused by 98, the entries counted.

## 3. Manager and old storage [L1]

- [ ] 3.1 `manager.rs`, `formats.rs`: one version, the choice by value removed. Verify: Off, a schedule, a session limit and a three-phase count stored before the mark; Off never waits (I4); no record rewritten by a start or by the mark (I6); nothing of the MQTT kind before the mark.
- [ ] 3.2 Limits over an unreadable installer record before the mark: explicit refusal (D4). `phases_defaulted` only for an unreadable record, and not stored. Verify in `config` and `api`; correct the texts and examples of `api/openapi.yaml`.
- [ ] 3.3 A function of `config` that recognises a record of an earlier format, used by `storage.rs` after the load to make the map read-only (D5). Verify: versions 0x01 and 0x7F with a valid CRC, a damaged record, a wrong key, a record of 0x81, a blank map; and a `RamFlash` map left byte-identical.

## 4. Robustness and host tool [L1]

- [ ] 4.1 Extend the existing property test on arbitrary bytes with valid-CRC entries, default size (I2). The existing power-cut tests of `nvs-map` run unchanged.
- [ ] 4.2 `nova-nvs`: the new format only; without `--phases` it writes an explicit 1. Verify: provision then inspect, without any value printed. Correct its README and the L2 expectations on `phases_defaulted`.

## 5. Conversion program [L1]

- [ ] 5.1 The throwaway program of D6, outside the workspace, both `config` versions (F14 first). It can wait until just before group 7. Verify on synthetic images: every kind and every earlier version converted with equal fields, absent records kept, a version-1 installer record and an unreadable record refused, no value printed.

## 6. Emulator and wrap-up

- [ ] 6.1 [L2] `test_image_validity.py`: a trial image over the old-format storage. Verify: no charge possible, not marked after 30 s, `nvs` byte-identical.
- [ ] 6.2 [L2] `test_ota_rollback.py`, in the existing crash scenario: Off with a schedule and a session limit during the trial. Verify: the previous image starts Off with all of it, and no warning about lost settings.
- [ ] 6.3 Size of `release esp32` and `test esp32s3`, static memory against 1.2 (limits in the design, Risks).
- [ ] 6.4 In `schema.rs`, how to add an option, with an example and the rules of D2. `tools/check.sh` once before the merge. `README.md` and the specs at the archive, after the archive of `m3-mqtt-discovery`.

## 7. The two devices [L3], with the owner

Separate session, with the hardware checks of `m3-mqtt-discovery`: convert first, then make those checks on the converted unit. Never the production unit. The owner confirms each flash in the session and gives the L3 result.

- [ ] 7.1 Test board: steps 1 to 5 of D6. Verify after a restart: login, limits and phase count, Wi-Fi, MQTT, schedule, energy, Off.
- [ ] 7.2 Test charger, only after 7.1 passes: the same.
