# Tasks

Levels: [L1] host, [L2] esp-emu, [L3] hardware (owner only; agents never tick them). Tests are named after their scenario. One agent that builds at a time, the other session included. Each group ends with one code review by an agent that did not write it.

## 0. Gates and probe (before any code)

- [ ] 0.1 Rebase the spec deltas on the archived `m2-solar-divert` and `m2-session-after-reload`, word by word. Verify: `openspec validate m2-session-limits --strict` passes and only the differences of this change remain
- [ ] 0.2 Probe static RAM and buffers on a throwaway branch (`esp-firmware-dev`): 12 B more in `UserSettings`, 32 B in `Charger`, a state buffer of 2,960 B. Verify: margin of `release esp32` at least 1,000 B with the `MAIN_BYTES` change noted, hub slot at most 1,024 B, a held upload still accepted beside one stream; figures in D9 [L1 size, L2]
- [ ] 0.3 Design review by a fresh `architect`. Verify: findings folded
- [ ] 0.4 Safety review by a fresh `safety-reviewer` on INV1 to INV8, D3 to D6 and the failure table. Verify: gate passed
- [ ] 0.5 The owner agrees to the proposal. Verify: recorded in design.md

## 1. `evse-core` (`senior-dev`)

- [ ] 1.1 "Session so far" in `EnergyTracker` with the restored base (D2). Verify: INV6 as a property test against `Meter`, with plug-ins, unplugs, restarts and link cuts [L1]
- [ ] 1.2 `Gate::SessionLimit` and its resolver input. Verify: "Session limit gate"; resolver properties extended [L1]
- [ ] 1.3 The limit in `UserSettings`, its two commands, counting and reaching. Verify: the scenarios of "One session limit at a time", "The limit counts charging from when it is set", "A reached limit pauses the charge", "Counting is not a settings change"; INV1 [L1]
- [ ] 1.4 What ends it: unplug, remove, replace, resume, button, leaving Off (D3). Verify: the scenarios of "Unplugging ends the limit", "A resume ends a reached limit", "Removing or replacing a reached limit reopens its gate"; INV2, INV4, INV5 on random sequences in the three modes [L1]
- [ ] 1.5 Restart (D4, D5). Verify: the scenarios of "The limit survives a restart"; INV3 on random orders of cut, restart, unplug and plug-in; hand-over of a pause by this gate [L1]
- [ ] 1.6 Code review by a read-only `senior-dev`, and `safety-reviewer` on the group. Verify: findings fixed or answered

## 2. `config` (`rust-dev`)

- [ ] 2.1 User record v2, written only with a limit; the assert of A6 reworded. Verify: "Unit that never used a session limit" with the golden v1 record unchanged, "Limit gone before going back", "Limit out of range in the record", arbitrary bytes, a golden v2 record [L1]
- [ ] 2.2 Writes before and after the image mark. Verify: "Off before the image mark", "Limit in force when going back", "Off right after a limit"; INV7 with the record read in v1, v2, absent and unreadable [L1]
- [ ] 2.3 Coalescing. Verify: "Limit stored", "Whole life of a limit", "Limit changed every second", "Automation tracking a limit" unchanged; INV8 [L1]
- [ ] 2.4 `nova-nvs`: the limit in `provision` and `inspect`; the wear run with v2 records. Verify: its tests; measured erases per write in D6 [L1]
- [ ] 2.5 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 3. `api` and firmware glue

- [ ] 3.1 Contract first: `openapi.yaml` for the two commands, `session_limit`, the gate name and `energy_out_of_range`. Verify: examples validate, `api_version` unchanged [L1]
- [ ] 3.2 Routes, commands, state field, stream comparison (`rust-dev`). Verify: the scenarios of "Session limit commands" and "State reports the session limit"; the widest state fits its buffer; a change of `used` alone follows the stream rate of today [L1]
- [ ] 3.3 Glue: the saved session given to the charger at boot; buffer, `ota.rs` assert and the figures of `test_stream_heap.py` (`esp-firmware-dev`). Verify: `release esp32` and `test esp32s3` build under their gates, margin at least 1,000 B; `test_stream_heap.py` passes [L1 size, L2]
- [ ] 3.4 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 4. Web UI and docs (`web-ui-dev`)

- [ ] 4.1 The choice "This charge" in the limit dialog. Verify: "Two hours", "Clock not set", "Smallest phone"; no "Planned" text left there; `tools/ui-size.sh origin/main` reported [L1]
- [ ] 4.2 Progress, banner and main action. Verify: "In progress", "Reached", "Set before plug-in", "No scrolling", "Session limit reached" in both languages [L1]
- [ ] 4.3 Help topic and guides, English and French, for non-technicians. Verify: the help check passes; the French says "firmware" and no developer term
- [ ] 4.4 Code review by a fresh `web-ui-dev`. Verify: findings fixed or answered

## 5. Emulated chain [L2]

- [ ] 5.1 Limit of 300 s: reached, `$FS`, unplug, next plug-in charges. Verify: a test in `tests/l2/` passes on `test esp32s3` [L2]
- [ ] 5.2 Power cut and Nova restart with a limit in progress and with a limit reached. Verify: the same test file [L2]
- [ ] 5.3 `tools/check.sh` on the merged tree. Verify: it passes [L1, L2]

## 6. Hardware [L3], owner

- [ ] 6.1 Update the bench board; set a limit of 5 min with the simulated car, see it stop, resume without limit. Verify: owner's report [L3]
- [ ] 6.2 With the limit reached, unplug the simulated car, plug it in again: it charges by itself (A3). Verify: owner's report [L3]
- [ ] 6.3 The page on the owner's phone in French: set, follow, remove. Verify: owner's report [L3]
- [ ] 6.4 A real car stopped by 2 h or 10 kWh: added to `v1-real-charger-validation`, not needed to archive. Verify: the line is there
