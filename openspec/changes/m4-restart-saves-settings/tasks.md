# Tasks

## 0. Review before the code

- [ ] 0.1 `safety-reviewer` on the design (the priority of the Off, D1 without the spacing of the modes, D2). Check: findings and answers noted here, `openspec validate m4-restart-saves-settings --strict` passes

## 1. Code

- [ ] 1.1 `crates/config/src/manager.rs`, `crates/api/src/reset.rs`: D1 and D2. Check: the four tests that fail today pass; new tests for a session limit, a mode Normal inside its 10 s spacing, 5,000 and 4,999 ms left, an Off that arrives during the write, and failing writes; `a_restart_waits_only_for_a_due_user_write` follows the new rule; the tests of the 30 s delay in normal use pass unchanged [L1]
- [ ] 1.2 `firmware/esp32/src/restart.rs` and its module doc. Check: `build.sh release esp32` passes its gate, size noted here
- [ ] 1.3 One code review, with `safety-reviewer`. Check: no high finding left

## 2. Emulator

- [ ] 2.1 New case in `tests/l2/test_reset.py`: a new permanent limit, then a restart asked at once: the unit comes back with it. Check: it passes, with the other tests of the file [L2]

## 3. Hardware, without a vehicle

- [ ] 3.1 Test charger, with the owner's agreement: the case of 2026-12-29 again (current changed, restart 12 s later). Check: the new current is kept, result noted here [L3]

## Workflow follow-up

- Archive with `README.md` in the same commit.
