# Tasks

Levels: [L1] host, [L2] esp-emu, [L3] hardware (owner only; agents never tick them). Tests are named after their scenario. One agent that builds at a time, the other session included. Each group ends with one code review by an agent that did not write it.

## 0. Gates and probe (before any code)

- [x] 0.1 (2026-12-24, on eaf0bdb5: the bases were already word for word, archive tried on a copy) Rebase the spec deltas on the archived `m2-solar-divert` and `m2-session-after-reload`, word by word. Verify: `openspec validate m2-session-limits --strict` passes and only the differences of this change remain
- [x] 0.2 (2026-12-24: **go**, figures in D9) Probe static RAM and buffers on a throwaway branch (`esp-firmware-dev`): 32 B in `Charger`, a view of 16 B, the four copies of the writer 16 B larger, a state buffer of 2,960 B. Verify: margin of `release esp32` at least 1,000 B with the `MAIN_BYTES` change noted, hub slot at most 1,024 B, on esp32s3 an upload still accepted beside two streams; figures in D9 [L1 size, L2]
- [x] 0.3 (2026-12-24: **go**, D4b and A13) Probe the boot lock (A13, D4b) with a throwaway patch (`esp-firmware-dev`): relay "reboot lock", `$FS`, 0xFE read, `$SB`. Verify: 0xFE stays, no relay closes, the vehicle flag follows an unplug; what the relay cannot prove is listed for 6.3; the source of the v8.2 controller is read too, the reference tree being v9 [L2]. No go: stop, architect
- [x] 0.4 Design review by a fresh `architect` (2026-12-24: go with fixes, one round, findings folded: D2, D4b, D6, D9, main action)
- [x] 0.5 Safety review by a fresh `safety-reviewer` (2026-12-24: passed with fixes, no high finding, three medium ones on D4b folded). The diff of 1.6 to 1.8 gets its own
- [x] 0.6 The owner agrees to the proposal. Verify: recorded in design.md (2026-12-24)

## 1. `evse-core` and `rapi` (`senior-dev`)

- [x] 1.1 "Session so far" in `EnergyTracker` with the restored base (D2). Verify: INV6 as a property test against `Meter`, with plug-ins, unplugs, restarts and link cuts [L1]
- [x] 1.2 `Gate::SessionLimit` and its resolver input. Verify: "Session limit gate"; resolver properties extended [L1]
- [x] 1.3 The limit, published in a view of its own under the settings revision (D6), its two commands, counting and reaching. Verify: the scenarios of "One session limit at a time", "The limit counts charging from when it is set", "A reached limit pauses the charge", "Counting is not a settings change"; INV1 [L1]
- [x] 1.4 What ends it: unplug, remove, replace (D3). Verify: the scenarios of "Unplugging ends the limit" without a restart, "Removing or replacing a reached limit reopens its gate"; INV5 [L1]
- [x] 1.5 What ends it: resume, button, leaving Off. Verify: the scenarios of "A resume ends a reached limit"; INV2, INV4 on random sequences in the three modes [L1]
- [x] 1.6 Boot lock in `rapi` (D4b). Verify: the scenarios of "A paused controller may be unlocked asleep"; the random sequences of "Link output invariants for the boot lock release" with the new pause target [L1]
- [x] 1.7 Boot lock in the charger. Verify: the scenarios of "The boot lock does not outlast a wait", "Lock released at night"; every present scenario on the lock with an external stop, a user pause, mode Off or another gate unchanged; the test oracle allows `$SB` in a wait only on a controller read asleep since Nova's `$FS`, and the two solar tests of a start after a reboot expect `$FE` alone; the factory reset hold after a release; INV9 [L1]
- [x] 1.8 Restart (D4, D5). Verify: the scenarios of "The limit survives a restart", the restart scenarios of "Unplugging ends the limit"; INV3 on random orders of cut, restart, controller reboot, unplug and plug-in; hand-over of a pause by this gate [L1]
- [x] 1.9 Code review by a read-only `senior-dev`, and `safety-reviewer` on the group (2026-12-24: no high finding; three medium ones: delay timer, age of the 0xFE reading, a hollow test leg; D4b and the specs follow). Verify: findings fixed or answered; the scenarios of "The sleep behind a release under a pause" and "Delay timer enabled on the controller" (fixed in `1470a7b0`, the fixes checked by the same `safety-reviewer`: can be closed)
- [x] 1.10 `$SC` sent again after a reboot (`senior-dev`; older than this change, found by its review): the link repeats the current frozen when it saw the reboot, up to about 4 s above a cap lowered since, on a charging controller without boot lock. The base spec already asks for the target in force, and 6 A at most while not synced ("Retries of control commands use the current target", "Controller reboot is handled immediately"). Verify: a link test (reboot, `$SC 32 V` unanswered, then `$SC 6 V`); the link oracle no longer accepts a repeat; the pause of 6 s after a boot leaves the properties of the charger (`Op::SlowBoot`, `charger_invariants`), 20,000 cases on three seeds; read by `safety-reviewer` (2026-12-24: can be closed) [L1]
- [x] 1.11 Tests asked by that reading (`senior-dev`). Verify: a directed scenario where the `$SB` of a pause crosses an instant unseen reset (the accepted "Left over" of D4b): `$FS` at the first reading that shows the charge, no `$FE`; `charger_invariants` counts the cases that end there; its press after an unseen boot waits for the reading that shows the boot, not for 6 s [L1]
- [x] 1.12 `$SC` right before every `$SB` (D4c, `senior-dev`; older than this change, found by a random case of 1.11). Verify: the `$SB` scenarios of "The current is set again right before a start"; the oracle judges every cap (solar, load shedding, user, installer) at each wake and no longer excuses an unread reboot before `$SB`; the failing seed passes and stays in the regressions; 20,000 cases on three seeds; read by `safety-reviewer` (2026-12-24, before the build: no unsafe path, six low points) [L1]
- [x] 1.13 The same `$SC` before every `$FE` (D4c, `senior-dev`; asked by that reading). Verify: "Unseen reset without a boot lock", "Current not confirmed", "Slow turns", "Wake never answered"; the oracle judges the caps at each `$FE` that can wake, 0xFF included; the frame lists of older tests gain one `$SC` and nothing else; read by `safety-reviewer` (2026-12-24, before the build: one medium point, the unanswered `$FE`, no second round) [L1]

## 2. `config` (`rust-dev`)

- [x] 2.1 User record v2, written only with a limit; the assert of A6 reworded. Verify: "Unit that never used a session limit" with the golden v1 record unchanged, "Limit gone before going back", "Limit out of range in the record", arbitrary bytes, a golden v2 record [L1]
- [x] 2.2 One value from settings and limit in `UserWriter`; writes before and after the image mark (`candidate`, `user_write`, D6). Verify: "Off before the image mark", "Limit in force when going back", "Off right after a limit"; INV7 with the record read in v1, v2, absent and unreadable [L1]
- [x] 2.3 Coalescing. Verify: "Limit stored", "Whole life of a limit", "Limit changed every second", "Automation tracking a limit" unchanged; INV8 [L1]
- [x] 2.4 `nova-nvs`: the limit in `provision` and `inspect`; the wear run with v2 records. Verify: its tests; measured erases per write in D6 [L1]
- [x] 2.5 Code review by a read-only `rust-dev` (2026-12-24: low findings only, on tests), and one question to `safety-reviewer`, Off (safe; one medium finding: a restart right after the limit is reached). Verify: findings fixed or answered, "Restart right after the limit is reached"

## 3. `api` and firmware glue

- [x] 3.1 Contract first: `openapi.yaml` for the two commands, `session_limit`, the gate name and `energy_out_of_range`. Verify: examples validate, `api_version` unchanged [L1]
- [x] 3.2 Routes, commands, state field, stream comparison (`rust-dev`). Verify: the scenarios of "Session limit commands" and "State reports the session limit"; the widest state fits its buffer; a change of `used` alone follows the stream rate of today [L1]
- [x] 3.3 (2026-12-24: figures in D9; `test_stream_heap.py` 4 passed and `smoke-pr` 7 passed on `test esp32s3` [L2]) Glue: the saved session and the saved limit given to the charger at boot, in place (`Charger::restore_session`); settings and limit from one snapshot to `observe_user` in `config_task.rs`, and to `api::reset::restart_waits_for_user_write`; buffer, `ota.rs` assert and the figures of `test_stream_heap.py` (`esp-firmware-dev`). Verify: `release esp32` and `test esp32s3` build under their gates, margin at least 1,000 B; `test_stream_heap.py` passes [L1 size, L2]
- [x] 3.4 (2026-12-24: low findings only, fixed) Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 4. Web UI and docs (`web-ui-dev`)

- [x] 4.1 (2026-12-24; UI +1,442 B gzip against origin/main) The choice "This charge" in the limit dialog. Verify: "Two hours", "Clock not set", "Smallest phone"; no "Planned" text left there; `tools/ui-size.sh origin/main` reported [L1]
- [x] 4.2 (2026-12-24) Progress, banner and main action. Verify: "In progress", "Reached", "Set before plug-in", "No scrolling", "Session limit reached" in both languages [L1]
- [x] 4.3 (2026-12-24) Help topic and guides, English and French, for non-technicians. The guides say when a new car needs a resume (D4, delay timer) and that a limit reached just before a power cut may count up to 5 min again. The way back to an older firmware starts with Off (Migration Plan). Verify: the help check passes; the French says "firmware" and no developer term
- [x] 4.4 (2026-12-24: review by reading, no high finding, findings fixed) Code review by a fresh `web-ui-dev`. Verify: findings fixed or answered
- [x] 4.5 One control for the current, the time and the energy of a limit (owner, 2026-12-25; `web-ui-dev`). Verify: the scenarios of "One control sets every value of a limit", "Smallest phone"; the guides say the new steps; `tools/ui-size.sh origin/main` reported [L1] UI +165 B gzip, 104,930 B, 5,662 B left.

## 5. Emulated chain [L2]

- [x] 5.1 Limit of 300 s: reached, `$FS`, unplug, next plug-in charges. Verify: a test in `tests/l2/` passes on `test esp32s3` [L2] (`test_session_limit.py`: reached after 301 s of guest time; the simulator reads no pilot while asleep, so the test wakes it to read the unplug)
- [x] 5.2 Power cut and Nova restart with a limit in progress and with a limit reached. Verify: the same test file, which fails if the glue forgets the saved session or the saved limit [L2] (checked by dropping each in `control::build`: no limit after the restart, then a count back at 0)
- [x] 5.3 `tools/check.sh` on the merged tree. Verify: it passes [L1, L2] (2026-12-24, 1037 s: soak, host, api, ui, firmware, l2, help)

## 6. Hardware [L3], owner

- [x] 6.1 Update the bench board; set a limit of 5 min with the simulated car, see it stop, resume without limit. Verify: owner's report [L3] **Run 2026-12-25 by the agent at the owner's request, on the owner's 4 MB board (ESP32 v1.0, `release esp32` `550b511a`, simulated controller on its RAPI line):** stopped after 300 s, no `$FE` for 40 s, "resume without limit" charges on; a Nova restart at 60 s keeps the count (60 → 63 s), one with the limit reached keeps it reached with no `$FE`. Every `$FE` came 8 to 9 ms after its `$SC 10`. **Confirmed by the owner on 2026-12-25.**
- [x] 6.2 With the limit reached, unplug the simulated car, plug it in again: it charges by itself (A3). Verify: owner's report [L3] **Same run:** the unplug ended the limit and the next car charged by itself, no resume sent (the simulator reads no pilot asleep: it was woken to read the unplug). **Confirmed by the owner on 2026-12-25.**
- [x] 6.3 With the limit reached, cut and restore the power of Nova and the controller, unplug the car a minute later, plug it in again: no relay click at power-up nor 30 s later, the page says if the car is there, and it charges by itself (A13). On a real v8.2 controller at least. Verify: owner's report [L3] **Moved, not run: `v1-real-charger-validation` 2.17** (owner 2026-12-25: no real car for now)
- [x] 6.4 The page on the owner's phone in French: set, follow, remove. Verify: owner's report [L3] **Confirmed by the owner on 2026-12-25** ("tout est ok coté UI"), with the sliders of 4.5.
- [x] 6.5 A real car stopped by 2 h or 10 kWh: added to `v1-real-charger-validation`, not needed to archive. Verify: the line is there (its 2.16)
- [x] 6.6 On the v8.2 controller: (a) its delay timer enabled, power cut inside its window with a limit reached: no relay click, and Resume starts the charge; (b) after a release, Nova unplugged from the controller: it stays asleep for 10 min. Verify: owner's report [L3] **Moved, not run: `v1-real-charger-validation` 2.18** (owner 2026-12-25: no real car for now)
