# Tasks

Levels: [L1] host, [L2] esp-emu, [L3] hardware (owner only; agents never tick them). Tests are named after their scenario. One agent that builds at a time, the other session included. Each group ends with one code review by an agent that did not write it.

## 0. Gates and probe (before any code)

- [x] 0.1 Rebase the spec deltas on `m2-solar-divert` (archived, 2026-12-24) and `m2-session-limits` (its final deltas, 2026-12-25), word by word. Verify: in a copy where `m2-session-limits` is archived, `openspec validate m2-schedule-boost --strict` passes without a note that the archive would refuse, and the change archives. In this worktree the note stays until `m2-session-limits` is archived. Left open: "Cloud in mode Solar" (D6b, A17)
- [x] 0.2 Probe static RAM, heap and buffers on a throwaway branch (`esp-firmware-dev`): the schedule on both cores, a level cell of 64 B, a state buffer of 3,120 B, the four copies of the writer with the schedule. Verify: margin of `release esp32` at least 1,000 B with the `MAIN_BYTES` changes noted, on esp32s3 an upload still accepted beside two streams; figures in D11 [L1 size, L2]. Known before the probe (`m2-session-limits` D9, measured 2026-12-24): on esp32s3 only 224 B are left for that upload, and a state buffer 176 B larger costs about 880 B; that chip has 59,160 B of static RAM above its floor, so give a part of it to the heap first. Measure also the frame of `control::build` (2,288 B; a `Charger` moved by value costs 9.8 KB, no test sees it)
- [x] 0.3 UI prototype on a throwaway branch (`web-ui-dev`): zone rule, slots page, Boost, texts in both languages. Verify: gzip size and both image sizes in D11; over 110,592 B the limit goes to 118,784 B with the figure recorded; over that, ask the owner before group 1 [L1 size]
- [x] 0.4 Design review by a fresh `architect` (2026-12-24: go with fixes, one round, findings folded: D6b, D7, D8, D11, "until unplug", order of the tasks)
- [x] 0.5 Safety review by a fresh `safety-reviewer` (2026-12-24: passed with fixes, no high finding; folded: D4b of `m2-session-limits`, D6b, D7, D8). The diff of group 3 gets its own
- [x] 0.6 The owner agrees to the proposal, the end of a Boost without sun included (D6). Verify: recorded in design.md (2026-12-24)
- [x] 0.7 Outside review (2026-12-24, Astra, by reading only: 12 findings, none against an owner decision; 11 folded, some with a smaller fix than proposed, 1 already solved by the code of `m2-session-limits` and pinned by scenarios). Where: D1, D2, D4, D6b, D7, D8, S1, S4 to S6, INV3, INV4, INV8 to INV10, the way back

## 1. `evse-core`: time and slots (`rust-dev`)

- [x] 1.1 Local time from UTC and a zone rule (D3). Verify: the scenarios of "Local time comes from a stored time zone"; INV11 against a table of about 2,000 instants written by a Node script from `Intl`, both committed [L1]
- [x] 1.2 Slots: in a slot, next change (D2). Verify: the scenarios of "Slots are weekly and in local time", "Clock changes shift no slot"; INV6; the scenarios "Next change in the missing hour", "Next change in the repeated hour", "Slot that loses a week"; `next_minute` against a reference that walks the UTC minutes of 15 days and converts each one, on random schedules placed around both changes, with a change of 30 min and a summer over January [L1]
- [x] 1.3 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 2. `config`: user record v3 (`senior-dev`)

- [x] 2.0 `Mode::Scheduled` as a value only, refused by every command until group 3. Verify: the existing suites pass; no command reaches it [L1]
- [x] 2.1 Schedule and zone, their validation, record v3 only when needed. Verify: "An invalid time zone is refused", "On without a slot", "Unit that never used a schedule", "Damaged slot", "Pair in the stored record", golden v1 and v2 records unchanged, arbitrary bytes [L1]
- [x] 2.2 One written value from two owners, the pair reduced when written, urgent changes of mode (D8). Verify: the scenarios of "The schedule is stored with the user settings", "No record pairs mode Scheduled with a missing schedule", "Mode Scheduled restored", "Solar right after Scheduled", "Scheduled right after Solar", "Flood of all modes", "Scheduled stored late when heap is low"; INV9, INV10 on random orders of modes, schedules and observations, with a power cut at each step and Off during a write [L1]
- [x] 2.3 Before the image mark: any version up to the one read. Verify: "Scheduled before the image mark", "Cleared before the image mark", "Cleared before the image mark with a session limit", each record decoded by the decoder of the version it must have; the scenarios of "A user record without a schedule keeps an older format" and "A user record without a session limit keeps an older format" [L1]
- [x] 2.4 `nova-nvs`: the schedule in `provision` and `inspect`, wear with the largest and a typical record. Verify: its tests; D8 updated with measured figures, third row at least 20 years [L1]. Measured: holds for the typical record, 12 years for the largest; accepted by the owner on 2026-12-25 (D8)
- [x] 2.5 Code review by a read-only `senior-dev`, and `safety-reviewer`. Verify: findings fixed or answered

## 3. `evse-core`: the decision and Boost (`senior-dev`)

- [x] 3.0 `Gates` on 16 bits and `Gate::Schedule`. Verify: "Schedule gate"; resolver properties extended [L1]
- [x] 3.1 Who decides now (D1) and mode Scheduled. Verify: the scenarios of "Mode Scheduled needs the schedule", "Mode Scheduled charges in the slots", "Nova is in a slot or not at every instant"; INV1, INV2 on random sequences [L1]
- [x] 3.1b Time unknown (D4), a start in progress and one without an answer (D6b). Verify: the scenarios of "Without a known time Nova is outside the slots", "A start in progress finishes first", "A start without an answer gives an external stop back"; INV5, INV12; INV3 on random sequences with lost answers, where no slot starts a charge after an external stop but by a new resume or a wake that was read [L1]
- [x] 3.2 Sun outside the slots and the hand-over by the clock (D6). Verify: the scenarios of "The sun may decide outside the slots", "A charge handed over by the clock needs sun at once", "The sun rules hold wherever the sun decides"; the mode Solar suite passes unchanged [L1]
- [x] 3.3 "Nova only waits" (D5). Verify: the scenarios of "A resume while waiting for the schedule is accepted", "Waiting for the schedule follows the rules of waiting for the sun", "Normal to Scheduled keeps every pause"; the `charge-control` scenarios run in the four modes; INV3; INV4 with `$FE` frames, final answers and starts read as 0x03 counted apart, one lost answer included, and at least one start in the plain case [L1]
- [x] 3.4 Goal. Verify: the scenarios of "A goal ends what the slots add": power cut before and after the save, car swapped behind the lock and after it [L1]
- [x] 3.5 Boost, how it starts (D7). Verify: the scenarios of "Boost charges now for a time or until unplug", "Boost never passes a current limit or a protection", "Starting a Boost is a resume", "Boost" of `session-limits` [L1]
- [x] 3.5b Boost, how it ends. Verify: the scenarios of "What ends a Boost", "The end of a Boost gives the charge back to the mode", "Boost writes nothing"; INV7; INV8 by the writes per record against the same run without slots or Boost, the end of a reached session limit tested apart [L1]
- [x] 3.6 Vocabulary: "raising temporary limit" in comments, tests and specs. Verify: `grep -ri boost crates` finds only the request to charge now
- [x] 3.7 Code review by a read-only `senior-dev`, and `safety-reviewer` on the group. Verify: findings fixed or answered

## 4. `api` and firmware glue

- [x] 4.1 Contract first: `openapi.yaml` for the resource, the commands, the mode, the state fields and the codes. Verify: examples validate, `api_version` unchanged [L1]
- [x] 4.2 Resource, commands, state (`rust-dev`). Verify: the scenarios of "Schedule resource", "Mode Scheduled in the API", "Boost commands", "State reports the schedule and the Boost", "Sun outside the slots", "Sun in a slot with the goal reached", "Schedule without a token"; the widest state fits its buffer [L1]
- [x] 4.3 Glue: the level cell, buffer, `ota.rs` assert, figures of `test_stream_heap.py` (`esp-firmware-dev`). Verify: both releases build under their gates, margin at least 1,000 B; `test_stream_heap.py` passes [L1 size, L2]
- [x] 4.4 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 5. Web UI and docs (`web-ui-dev`)

- [x] 5.1 Zone rule from the browser. Verify: for every zone of `Intl.supportedValuesOf`, the rule equals the browser every hour for three years, and in the minutes before and after each change, or the zone is reported as irregular; the number of irregular zones is written in D3 [L1]
- [x] 5.2 Schedule page: switch, slots, goal, sun option. Verify: the scenarios of "The schedule is an option", "The Schedule page edits slots in plain words"; `tools/ui-size.sh origin/main` reported [L1]
- [x] 5.2b Time zone and charger time on that page. Verify: the scenarios of "The time zone is proposed by the browser", "Time unknown" with no session [L1]
- [x] 5.3 Fourth mode and its banners. Verify: the scenarios of "The Charge screen says what the schedule decides", "Waiting for a slot", "Outside the slots", "Save in a slot", "Schedule off in mode Scheduled", in both languages at 360×640 [L1]
- [x] 5.3b Boost on the Charge screen. Verify: the scenarios of "Boost is one tap away when it helps", "Duration of a Boost", "Time left of a Boost", "Installer actions during a link loss" [L1]
- [x] 5.4 Size within the limit set after 0.3. Verify: `tools/ui-size.sh origin/main` in D11
- [x] 5.5 Four help topics, the guide page in both languages, links from the start page and from the solar guide, the three warnings of D10. Verify: the help check passes; read once by someone who did not write it; the way back of the guide followed step by step on the emulated unit ("Way back to an older version") [L2] **Done 2026-12-25:** read by the reviewer of 5.6. The way back was followed step by step on the 4 MB bench board instead of the emulated unit, in its own page in French: mode Off, limit removed, schedule cleared, one minute without a warning, then `550b511` installed (mode Off, 32 A kept, no warning) and `2dcd776` again. `550b511` already knows session limits: a firmware older than them was not tried on the board.
- [x] 5.6 Code review by a fresh `web-ui-dev`. Verify: findings fixed or answered

## 6. Emulated chain [L2]

- [x] 6.1 A slot two minutes ahead with a local time server: waits, starts, stops, starts again; no answer from the time server, then no server set: waits, then Boost. Verify: a test in `tests/l2/` passes on `test esp32s3` [L2]
- [x] 6.2 Power cut and Nova restart: in a slot, outside, during a Boost. Verify: the same test file [L2]
- [x] 6.3 Flash writes over a slot start, a slot end and a Boost. Verify: no `config: store User` line in the log, and as many of `Energy` as for the same charge in mode Normal [L2]
- [x] 6.4 `tools/check.sh` on the merged tree. Verify: it passes [L1, L2]

## 7. Hardware [L3], owner

- [x] 7.1 On the bench board with the simulated car: a slot, its end, a Boost of 15 min. Verify: owner's report [L3] **Run 2026-12-25** on the 4 MB board (`5a68e1a`, then `2dcd776`), simulated car and controller, by the agent: a slot of 3 min starts 32 s after its edge (30 s dwell included), stops 1.7 s after its end; no `$FE` before nor after; a Boost starts within 2 s and stops in 2.3 s; a Boost of 15 min ends by itself after 904 s. Update accepted beside 3 open streams. A goal of 1 kWh pauses the charge at 1001 Wh, and nothing restarts it. **Confirmed by the owner on 2026-12-25.**
- [x] 7.2 On the owner's phone in French: first setting of the schedule, zone and time right. Verify: owner's report [L3] **Run 2026-12-25** by the agent with a phone-sized browser on the board: it found that the zone rule was right only on whole minutes (fixed in `2dcd776`); then the rule of Paris is stored with its summer time, and the charger time is right. **Confirmed by the owner on 2026-12-25** ("tout est ok coté UI"), on the 4 MB board with `f6e5c4d`: the stored rule of Paris and the charger time read right.
- [x] 7.3 Cut the power during a slot, then restore it: the charge starts by itself. Verify: owner's report [L3] **Run 2026-12-25** with a restart of Nova only: `$FS`, then `$FE` 37 s later. **Real power cut by the owner on 2026-12-25** (`f6e5c4d`, simulated car and controller, the controller cut too): off for 15 s in a slot, then charging again by itself 4 s after the page answered, with the slot and the mode kept, no warning, no command needed. The time was known before the controller answered, so this run did not show the wait for the time; the restart above did.
- [x] 7.4 A real car charged at night by a slot after hours of waiting (R3): added to `v1-real-charger-validation`, not needed to archive. Verify: the line is there

## Found on the way, not part of this change

An older defect of the RAPI link, present on `main` before this change (`crates/rapi` is untouched here). Found on 2026-12-25 by the random draw of `scenario_random_voltage_sequences` after 4,607 cases [L1]; it needs its own fix and safety review.

- A link starts its sequence ids at 1. When Nova restarts while the controller holds unanswered frames in its boot, the late answers to the frames of the old link carry ids that the new link uses again.
- In the case found, the late `$NK :07` to an old `$SV` is taken as the answer to the seventh `$GV` of the new link. The link then reports the controller unsupported, and only an `$AB` or a restart of Nova leaves that state. The `$AB` of that boot was lost.
- Effect: the "unsupported controller" gate stays closed, no charge starts, no control command is sent.
- Seed, to put back in `crates/rapi/tests/link_voltage_props.proptest-regressions` with the fix: `cc fe20467cb6af94fe981491665508dc7d319c4f2ebb969ee19785fc5274a315fe`. Until then that test can fail by chance.
