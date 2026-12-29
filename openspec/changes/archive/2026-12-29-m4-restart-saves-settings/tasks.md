# Tasks

## 0. Review before the code

- [x] 0.1 `safety-reviewer` on the design (the priority of the Off, D1 without the spacing of the modes, D2). Check: findings and answers noted here, `openspec validate m4-restart-saves-settings --strict` passes. Done 2026-12-29: no path raises a current. Fixed in the design: a permission with an end that `poll_write` clears, given only after the state as of the request and never with read-only storage; `config` delta added, `Storage that fails` reworded, failure modes completed. Accepted: a commissioning at the very moment of a restart may come back at 6 A

## 1. Code

- [x] 1.1 `crates/config/src/manager.rs`, `crates/api/src/reset.rs`: D1 and D2. Check: the four tests that fail today pass; new tests for a session limit, a mode Normal inside its 10 s spacing, 5,000 and 4,999 ms left, an Off that arrives during the write, and failing writes; the permission in the random power cuts of `config`; the tests of the 30 s delay in normal use pass unchanged [L1]. Done 2026-12-29: `config`, `api` and `nvs-map` pass
- [x] 1.2 `firmware/esp32/src/restart.rs` and its module doc. Check: `build.sh release esp32` passes its gate, size noted here. Done 2026-12-29: `release esp32` 1,364,480 B (headroom 58,384 B)
- [x] 1.3 One code review, with `safety-reviewer`. Check: no high finding left. Done 2026-12-29 by `safety-reviewer`: no high or medium finding; two tests strengthened, stale text of the design corrected, self-check below

## 2. Emulator

- [x] 2.1 New case in `tests/l2/test_reset.py`: a new permanent limit, then a restart asked at once: the unit comes back with it. Check: it passes, with the other tests of the file [L2]. Done 2026-12-29 on `test esp32s3`: the limit is stored between the request and the restart, wait of 250 ms; the 11 tests of the file pass, and 9 others around a restart (setup, meter, history). Not run here, left to the nightly: the update tests

## 3. Hardware, without a vehicle

- [x] 3.1 Test charger, with the owner's agreement: the case of 2026-12-29 again (current changed, restart 12 s later). Check: the new current is kept, result noted here [L3]. Done 2026-12-29 on the test charger (`0f5e1cd`, controller D9.0.0.legacy, no vehicle): 13 A set 12 s before a requested restart is kept (12 A before), the unit answers again 2.2 s after the request; then back to 12 A. Not tried there: a schedule, a charge, a setting changed just before an update

## Safety self-check of 1.1 and 1.2

- Check then use: the permission is given and the pending write is judged under one hold of the manager's lock; the check after the log flush does both again with no `.await` before the reset.
- Awaits: none added.
- Cancellation: none; a restart ends in the reset. A permission left behind by a hold ends at its time.
- Partial failure: a refused write is tried again every second while 5,000 ms are left, then the stored values come back; a store in flight is waited for as before.
- Time and ordering: the last start is computed with the `now` of the remaining time; an Off keeps the first place in `next_op` and its own due time.
- Invariants: no current is raised, no cap is touched, a mode is stored only if the user set it. Limit of the tests: that `restart.rs` gives the permission only after the observation and the publish is checked by reading, not by a host test.

## Workflow follow-up

- Archive with `README.md` in the same commit.
