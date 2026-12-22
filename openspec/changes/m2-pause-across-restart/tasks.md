# Tasks: m2-pause-across-restart

Order: 0.1 and 0.2 first, with their results folded into `design.md` before 2.2. Group 4 (host only, already started) and 1.1 are independent; 1.2 needs both. Then 2, 3, 5, 6, 7, 8. One code review for all the code (3.1). Implementers run the tests of the crates they touched only.

## 0. Probes and reviews before implementation

- [x] 0.1 Probe image on a probe branch, never merged (`esp-firmware-dev`): `test` kind, the control loop writes a counter and a check word to the note's 12 B; at boot, log the words and the reset cause, then clear them; measure the cycles of one load, one store and the three-store write from the control loop, idle and with Wi-Fi traffic, over 1,000 calls. Verify on esp-emu (`esp32s3`): the words and the cause after an installer restart, `POST /debug/panic` on both cores and `POST /debug/hang`; blank `otadata` and one entry. Design A11, A12 updated [L2]. Done on 2026-12-22 (0a22b195, never merged): words intact in every case, causes 3 and 7 as expected; the app never sees a blank `otadata` (A14)
- [ ] 0.2 One hardware run of the same image, `esp32`, on the 16 MB v3.0 dev board (two running cores), controller emulated through the dongle (owner, or the coordinator on the owner's instruction). Verify: the words are kept after an installer restart (cause 3), a panic on each core (cause 3) and a hang (cause 7); zero after a power cycle; worst cost of a write from the control loop. Design A11 to A13, D3 and D6 updated; if cause 7 loses the words, it leaves D6 (R6); above 20 µs, D3 is reopened before 2.2 [L3, owner]. First half done on 2026-12-22, on the 4 MB v1.0 board (one core used), by OTA on the owner's go: words intact after a restart, two panics (cause 3) and two hangs (cause 7), zero after a power cut (cause 1), 8.0 µs at worst, so 2.2 may start. Open: the same on a v3.0 chip
- [x] 0.3 Design review of `design.md` and the spec deltas by a fresh `architect`. Verify: findings folded, listed under "Reviews"
- [x] 0.4 `safety-reviewer` on the design: D2 to D7, the failure-mode table, R1. Verify: gate passed once F1 to F4 are in; findings folded, listed under "Reviews"
- [x] 0.5 Owner answers Q1. Verify: the answer is recorded in `design.md`; if it is not the recommendation, D8 and the deltas are amended before 1.1 [owner]

## 1. The charging core offers its pause (`senior-dev`)

- [ ] 1.1 `StartHint::UpdateHandover` renamed `OwnPause`; `Charger::own_pause_to_hand_over` with the four rules of D2 and the `debug_assert` on the latches; the takeover drops the hint when the first reading shows the boot lock or has no vflags. Verify: a table test where each rule fails alone; tests named after the scenarios "External stop latched before the gate closed", "Pause before the boot lock is released", "User pause during a gate pause", "Nova resumes", "Taken-over pause not yet confirmed", "No note for an external stop after a refused resume", "Second crash before the taken-over pause is confirmed", "User pause before a restart", "Controller rebooted while Nova was down", "Restart during a load shedding stop", "User pause before the first reading", "Restart with fallback min and no reading", "Restart with fallback stop and no reading" [L1]
- [ ] 1.2 One proptest function of its own (the stored seeds of the others keep their meaning) for P6, P7, P9 and P11. Operations of `charger_invariants`, plus: "the next `$AT` is lost", and a crash that rebuilds the charger from the stored settings, with the hint only if the pause was offered at that moment, after a random blind time in which the controller may be woken, or rebooted with its boot lock enabled, **delay timer included, valid or not**. The harness keeps its own record of external stops, user pauses, Off and relay openings across the crash; a controller that comes back awake from a reboot in the blind time ends a user pause and an external stop in that record, as a power cut does today. Not generated: a stop at the button while Nova owns it (A20), and R1 (no boot lock; a timer that wakes and sleeps the controller within the blind time). Verify: 10,000 cases locally; it fails without 4.1, without the lock check of the takeover, and without each rule of D2 in turn, or the task report explains why not [L1]

## 2. The note (`rust-dev` for 2.1, `senior-dev` for 2.2)

- [ ] 2.1 `api`: the view of `Slots` (`switched`, the switch's sequence, "no slot open") given to a closure in the critical section; the pure decision of the words to keep, from the offer, the view and the own number; the cause filter in front of `note_read` (`None` as the entry for a cause other than 3 or 7; no new `NoteRead` variant). Remove `handover_verdict`, `handover_note`, `NoNote`. Verify: table test over offer × slot state × switch (none, held, not held, restored) × own number (sequence, none); the filter with causes 1, 3, 7, 9, 15, 16, and garbage words; the scenarios "Another reset cause", "New image rolled back", "Unit flashed over USB", "Stale note after a downgrade"; P1 and P3 as a model test that interleaves submit, clear, queue, apply and keep in every order [L1]
- [ ] 2.2 Firmware glue (D3 to D6, D9): `take` right after `esp_hal::init`, `judge` after `storage::boot`, `keep` after every `poll_transmit` and before the write, its log line outside the critical section; the two lines of `doorbell()` swapped; one clear-and-queue function with the sending side of `CMD` private to its module; the clear in `begin_switch`; `restart.rs` loses its part. Test images: the line `boot: hand-over words`. The `no-handover-note` image neither reads, sets nor clears. Verify: builds for both chips with `NOVA_LINT=1`; `build.sh` note check passes; size, statics and main-stack margin of `release esp32` and `test esp32s3` recorded in D9, margin at least 1,000 B [L1]

## 3. Code review

- [ ] 3.1 One review of groups 1, 2 and 4 by a read-only `senior-dev` that wrote none of it. Verify: findings folded; P2 to P4 checked by reading (one caller sets the note, one function queues a command)

## 4. Off time after an unseen closure (`senior-dev`; a commit of its own)

- [ ] 4.1 `closure_unseen` in `RunLatches` (D7), and the module and field docs. Reproduce first, through `ChargerHarness` with the `$AT 03` lost: the scenarios "Pause after a wake whose relay closure was not seen", "Sleep after a wake whose relay closure was not seen", "Asleep before and after a wake" (`$FE` accepted, and unanswered) and "Only an outcome ends the watch on a wake". Verify: they fail before the fix and pass with it; "Controller that stays in state 0x00 after the boot lock release" (P10), and unit tests for a reboot, a reading of 0x00 and of 0xFE while the `$FE` is pending, and a `$SB`; every existing test and seed of `evse-core` passes unchanged [L1]

## 5. Emulated chain (`esp-firmware-dev`)

The relay's controller starts with its boot lock shown until Nova's first `$SB`. Each test below waits for that `$SB` before the pause, or there is no note (D2 rule 4).

- [ ] 5.1 Takeover, reusing `test_shedding.py::test_scenario_update_during_a_shedding_stop` with other resets, on a freshly flashed unit (entry 1): installer restart, panic on core 0, panic on the control loop, hang of the control loop. Verify for each: `boot: hand-over note valid`, "paused by Nova" at every state read, no `$FE` within 30,000 ms, one `$FE` after two live readings and the dwell, no Resume sent [L2]
- [ ] 5.2 No note, same set-up: a pause command answered 200, then a panic; the control loop hung, then mode Off sent (504), then the watchdog; a stop before the first `$SB`, then a panic. Verify: `none` in the boot line, no `$FE` in 60 s, a Resume works (after leaving Off, if it was stored) [L2]
- [ ] 5.3 F2: during a stop, update to a `--fail-boot-early` image. Verify: its first boot logs `boot: hand-over words <N>`, its second `none` [L2]
- [ ] 5.4 Existing hand-over tests adapted: the boot lock released before the pause in all of them; `test_ota_handover.py` (the note line comes from the control loop; downgrade still `stale`), `test_ota_hold.py` "Crash during an upload" (now `valid`, one `$FE`), `test_ota_refusals.py` (foreign switch: `none`), `test_ota_rollback.py` (previous image `stale` or `none`, no `$FE`). `tests/l2/README.md` and `shard.py` updated. Verify: these files pass on `test esp32s3` [L2]

## 6. Texts

- [ ] 6.1 (`rust-dev`) `docs/load-shedding.md`, English, for non-technical readers: under "Charge at 6 A", add to the last sentence, for example: "But if Nova restarts, it forgets the last values: the car may then charge at 6 A until new values arrive, for as long as that takes." Under "A limit that changes during the day", whatever the choice for a meter that stops: a limit sent by home automation, 0 included, is forgotten when Nova restarts, unless it is published **retained**, as the recipe already asks (link to its section 5). Rewrite the row "Charging stays paused after a power cut, and there is a **Resume** button": when it can still happen (after a power cut, also if Nova is restarted or updated during the first pause; two restarts in a row; someone else stopped the charge). `api/openapi.yaml`: `paused_by` `external` says "found asleep at Nova start, unless Nova itself had paused it". `firmware/esp32/README.md` "Hand-over note": who sets it, when, the log lines, the causes. Verify: the guide read by a fresh agent with no project context, and owner approval recorded here; the API contract test passes; `git diff --exit-code firmware/esp32/ui` is clean [L1]

## 7. Integration checks

- [ ] 7.1 `tools/check.sh` on the merged tree, `openspec validate m2-pause-across-restart --strict` (coordinator). Verify: green [L1, L2 smoke]
- [ ] 7.2 **Mandatory before archiving:** `safety-reviewer` on the whole diff, with P1 to P11. Verify: gate passed, findings folded

## 8. L3, owner only

- [ ] 8.1 One session on the test charger .147, no vehicle, frames and log from the debug console, the boot lock released (state A shown, `$SB` seen) before the first stop. Verify, in this order: (a) load shedding on, the power limit under the house load, `control: hand-over note set`; installer restart; limit raised above the house load: `boot: hand-over note valid`, never `external`, one `$FE` after two live readings and the 30 s dwell, no Resume, state A; (b) same stop, a pause command, restart, limit raised: `none`, "Paused by the controller", no `$FE` for 5 minutes, then a Resume works; (c) an update by OTA during a stop: the note names the new sequence and the new image takes the pause over [L3]

## Workflow follow-up

- For `v1-real-charger-validation` (the coordinator adds them there): a vehicle plugged in, a shedding stop, a restart, and the charge resumes by itself; a controller button wired, pressed during a restart in a shedding stop (with its 6.1 and 6.4).
- At archive: `plans/` and the Purpose of `openspec/specs/firmware-update/spec.md` if they tie the note to updates only.
