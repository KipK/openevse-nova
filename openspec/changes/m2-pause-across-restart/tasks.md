# Tasks: m2-pause-across-restart

Order: group 0 first, with its results folded into `design.md`. Then groups 1 and 4 (host, independent), 2, 3, 5, 6. Each group ends with one code review by an agent that did not write it (read-only `senior-dev`: safety path). Implementers run the tests of the crates they touched only.

## 0. Probes and reviews before implementation

- [ ] 0.1 Probe image on a probe branch, never merged (`esp-firmware-dev`): `test` kind, core 1 writes a counter and a check word to the note's 12 B; at boot, log the words and the reset cause, then clear them; measure the cycles of one load, one store and the three-store write from core 1, idle and with Wi-Fi traffic, over 1,000 calls. Verify on esp-emu (`esp32s3`): the words and the cause after an installer restart, `POST /debug/panic` on both cores and `POST /debug/hang`; blank `otadata` and one entry. Design A11, A12 updated [L2]
- [ ] 0.2 The same image, `esp32`, on a dev board with two running cores (16 MB v3.0) and on the 4 MB v1.0 board, controller emulated through the dongle (owner, or the coordinator on the owner's instruction). Verify: the words are kept after an installer restart (cause 3), a panic on each core (cause 3) and a hang (cause 7); zero after a power cycle; worst cost of a core-1 write. Design A11 to A13, D3 and D6 updated; if cause 7 loses the words, it leaves D6 (R6); above 20 µs, D3 takes its fallback [L3, owner]
- [ ] 0.3 Design review of `design.md` and the spec deltas by a fresh `architect`. Verify: findings folded, listed under "Reviews"
- [ ] 0.4 `safety-reviewer` on the design: D2 to D7, the failure-mode table, R1. Verify: gate passed, findings folded
- [x] 0.5 Owner answers Q1. Verify: the answer is recorded in `design.md`; if it is not the recommendation, D8 and the deltas are amended before 1.1 [owner]

## 1. The charging core offers its pause (`senior-dev`)

- [ ] 1.1 Rename `StartHint::UpdateHandover` to `OwnPause` and its doc comments (no behaviour change). Verify: `cargo test -p evse-core` [L1]
- [ ] 1.2 `Charger::own_pause_to_hand_over` (D2). Verify: a table test of every rule that fails alone, and the scenarios "External stop latched before the gate closed", "User pause during a gate pause", "Taken-over pause not yet confirmed" [L1]
- [ ] 1.3 Scenarios of the takeover: "Restart during a load shedding stop" (no `$FE` before 30,000 ms, one after two live readings and the dwell), "User pause before the first reading"; the offer comes back within one status poll of a boot with a gate closed (A18); it is gone when `poll_transmit` returns the `$FE` (P2). Verify: tests named after the scenarios [L1]
- [ ] 1.4 Proptest of P6 and P7, in a test function of its own so that the stored seeds of the others keep their meaning: a `Crash` operation rebuilds the charger from the stored settings, with the hint only if the pause was offered at that moment, after a random blind time during which the controller may be woken, slept by its button or rebooted (without the delay timer, R1). The harness keeps its ground truth of external stops, user pauses and Off across the crash; an external stop made during the blind time while the button is owned is not generated (A20). Verify: 10,000 cases locally; a mutation that drops each rule of D2 in turn is caught, or explained in the task report [L1]
- [ ] 1.5 Code review of the group. Verify: findings folded

## 2. The note's words and number (`rust-dev`)

- [ ] 2.1 `api::queue::Slots`: the boot entry (one `u32`, set once before core 1 starts), and a view, given to a closure inside the critical section, with the entry of the next boot (D5) and "no slot open". `api::handover`: the pure decision of the words to keep. Remove `handover_verdict`, `handover_note`, `NoNote`. Verify: table test over offer × slot state × switched (held, not held, restored) × entry (sequence, blank, none); P1 and P3 as a model test that interleaves submit, clear, apply and keep in every order [L1]
- [ ] 2.2 `note_read` with the reset cause and the blank-`otadata` number; `NoteRead` gains the refused cause. Verify: table test with causes 1, 3, 7, 9, 15, 16; garbage words by proptest; the scenarios "Brownout", "New image rolled back", "Unit flashed over USB", "Stale note after a downgrade" [L1]
- [ ] 2.3 Code review of the group. Verify: findings folded

## 3. Firmware (`senior-dev`, `esp-firmware-dev` for 3.3)

- [ ] 3.1 `handover_note.rs`: `keep` (compare, write on a difference, order of D3, log line on a change), `clear`, `boot_hint` with the cause. The `no-handover-note` image neither reads, sets nor clears. Verify: builds for both chips; `build.sh` note check passes [L1]
- [ ] 3.2 `control.rs` `transmit` calls `keep` after every `poll_transmit`, before the write (D3). `command_path.rs` and `reset_path.rs` clear between the submit and `try_send` (D4). `ota.rs` `begin_switch` clears right after `Upload::switch` succeeds (D5). `restart.rs` loses `decide_note`, `log_note` and the write, and its module doc is updated. Test images: `WORST_NOTE_US` in `/debug/stats`. Verify: builds with `NOVA_LINT=1`; a search shows one caller that sets the note (P4) [L1]
- [ ] 3.3 `validity.rs`: the number for a blank `otadata` (`Standing::no_entry`), `None` when it cannot be read or selects another slot; carried to `Slots` and `boot_hint` in `main.rs` before the `Charger` exists. Verify: builds; the `nvs-map` cases of `no_entry` still pass [L1]
- [ ] 3.4 Budgets of D9 on `release esp32` and `test esp32s3`. Verify: size, statics and main-stack margin recorded in D9; margin at least 1,000 B [L1]
- [ ] 3.5 Code review of the group. Verify: findings folded, P2 to P4 checked by reading

## 4. Off time after an unseen closure (`senior-dev`; a commit of its own)

- [ ] 4.1 Reproduce first: the scenarios "Pause after a wake whose relay closure was not seen" and "Sleep after a wake whose relay closure was not seen" through `ChargerHarness`, with the `$AT 03` lost. Verify: both fail on the tree without 4.2 [L1]
- [ ] 4.2 `closure_unseen` in `RunLatches` (D7), and the module and field docs. Verify: 4.1 passes; "Controller that stays in state 0x00 after the boot lock release" (P10), and unit tests for a reboot, a reading of 0x00 while the `$FE` is pending, and a `$SB`; every existing test and seed of `evse-core` passes unchanged [L1]
- [ ] 4.3 Proptest of P9 in a test function of its own: the operations of `charger_invariants` plus "the next `$AT` is lost". Verify: fails without 4.2 (seed stored), passes with it over 10,000 cases [L1]
- [ ] 4.4 Code review of the group. Verify: findings folded

## 5. Emulated chain (`esp-firmware-dev`)

- [ ] 5.1 New file `tests/l2/test_restart_pause.py`, on a unit with a blank `otadata`, with a load shedding stop: installer restart, panic on core 0, panic on the control loop, hang of the control loop. Verify for each: the boot line says `valid`, the status is "paused by Nova" at every state read, no `$FE` within 30,000 ms, one `$FE` after two live readings and the dwell, no Resume sent [L2]
- [ ] 5.2 Same file, no note: a pause command answered 200, then a panic; Off, then a panic (the unit is in Off or "paused externally", never resumed); an external stop (console `$FS`) latched before the stop; the control loop hung, then a pause command, then the watchdog; the link cut, then a panic. Verify: `none` in the boot line, no `$FE` in 60 s, a Resume works [L2]
- [ ] 5.3 Same file: two panics in a row before the first confirmation (second boot `none`); a slow loop of three panics during one stop (each boot `valid`, no `$FE` within 30,000 ms of any boot). Verify: as stated, and the time from a boot to the note being set again is recorded in D2 [L2]
- [ ] 5.4 Update the hand-over tests: `test_ota_handover.py` (the note line now comes from the control loop; downgrade still `stale`), `test_ota_hold.py` "Crash during an upload" (now `valid`, one `$FE`, `otadata` unchanged), `test_ota_refusals.py` (foreign switch: `none`), `test_ota_rollback.py` (a new image that crashes: previous image `stale` or `none`, no `$FE`). `tests/l2/README.md` and `shard.py` updated. Verify: these files pass on `test esp32s3` [L2]
- [ ] 5.5 Worst `WORST_NOTE_US` and RAPI gap during `test_mqtt_flood.py`. Verify: figures in D9; the gap is no worse than on main, within its spread [L2]

## 6. Texts

- [ ] 6.1 `docs/load-shedding.md`: rewrite the row "Charging stays paused after a power cut, and there is a **Resume** button" (when it can still happen: Nova lost power or restarted twice in a row, or someone else stopped the charge), and add the sentence of Q1 under "Charge at 6 A". English, for non-technical readers. Verify: read by a fresh agent with no project context; owner approval recorded here (`rust-dev`)
- [ ] 6.2 `api/openapi.yaml`: `paused_by` `external` says "found asleep at Nova start, unless Nova itself had paused it". `firmware/esp32/README.md` "Hand-over note": who sets it, when, the log lines, the causes. No web UI change: the `gate` and shedding texts already say that charging resumes by itself. Verify: the API contract test passes; `git diff --exit-code firmware/esp32/ui` is clean [L1]

## 7. Integration checks

- [ ] 7.1 `tools/check.sh` on the merged tree, `openspec validate m2-pause-across-restart --strict` (coordinator). Verify: green [L1, L2 smoke]
- [ ] 7.2 **Mandatory before archiving:** `safety-reviewer` on the whole diff, with P1 to P10. Verify: gate passed, findings folded

## 8. L3, owner only (test charger .147, no vehicle; frames and log from the debug console)

- [ ] 8.1 Replay of `m2-load-shedding` 9.5: load shedding on, the power limit under the house load, the stop confirmed (`control: hand-over note set`); installer restart; then raise the limit above the house load. Verify: `boot: hand-over note valid`; the state never shows `external`; one `$FE` after two live readings and the 30 s dwell, without a Resume; the controller back in state A [L3]
- [ ] 8.2 Same stop, a pause command, then an installer restart, then raise the limit. Verify: `boot: hand-over note none`, "Paused by the controller", no `$FE` for 5 minutes, then a Resume works [L3]
- [ ] 8.3 Console `$FS` while awake with shedding off (an external stop), then a shedding stop, an installer restart, and the limit raised. Verify: no note, no `$FE` for 5 minutes [L3]
- [ ] 8.4 Update by OTA during a shedding stop. Verify: the note names the new sequence and the new image takes the pause over [L3]
- [ ] 8.5 Crash on hardware, on the dev board of 0.2 with the `test esp32` image (release images have no crash hook, so not on .147): a panic and a hang during a shedding stop. Verify: `valid` both times, one `$FE` after the dwell; `WORST_NOTE_US` recorded in D9 [L3]

## Workflow follow-up

- For `v1-real-charger-validation` (the coordinator adds them there): a vehicle plugged in, a shedding stop, a restart, and the charge resumes by itself; a controller button wired, pressed during a restart in a shedding stop (with its 6.1 and 6.4).
- At archive: `plans/` and the Purpose of `openspec/specs/firmware-update/spec.md` if they tie the note to updates only.
