# Tasks

## 0. Reviews before any code

- [ ] 0.1 Design review by `architect`, then `safety-reviewer` (the stored Off, D2 and D3 above all); fix the findings, ask the owner if one changes the 10 s. Check: findings and answers noted here, `openspec validate m4-restart-waits --strict` passes

## 1. Limits

- [ ] 1.1 `crates/api/src/reset.rs`: `RESTART_WAIT_MS` = 10,000, `RESTART_WRITE_MIN_LEFT_MS` = 5,000 for the meter save and the history steps, `ENERGY_FLUSH_SLOW_OP_MS` and `last_op_ms` removed. Check: tests of the limit reached, of a store of 3,300 ms followed by an Off, of a meter save at 5,000 and 4,999 ms left, and of a history step at both; `cargo test -p api -p nvs-map` passes (`ota_stepper.rs` copies the limit) [L1]
- [ ] 1.2 Firmware: `restart.rs` and its module doc, `LAST_OP_MS` removed from `config_task.rs`. Check: `build.sh release esp32` and `test esp32s3` pass their gates, sizes noted here
- [ ] 1.3 Code review of the group by `senior-dev`, and by `safety-reviewer`. Check: no high finding left, notes here

## 2. Emulator

- [ ] 2.1 Delays chosen around 2,000 ms: `test_image_validity.py` (8,000 ms) and the Off after the switch in `test_ota_timing.py` (8,000 ms) go above 10,000 ms; comments and assertions of `test_setup_restart.py`, `test_reset.py` and `test_session_limit.py` follow. Check: these tests pass, and the first two fail with the hold or the patient wait removed [L2]
- [ ] 2.2 New test: `config-delay` of 4,000 ms, mode Off, then a restart: the unit comes back in Off, and one with nothing to store restarts without waiting. Check: it passes, and the Off case fails with a limit of 2,000 ms [L2]
- [ ] 2.3 `tests/l2/test_session_history.py` and `test_energy_meter.py`, then `tools/check.sh` on the merged tree. Check: every job passes [L1, L2]

## 3. Hardware, without a vehicle

- [ ] 3.1 Test charger, with the owner's agreement to restart it: a setting changed, then a restart at once; the setting is kept and the restart is as quick as before. Check: result noted here [L3]

## Workflow follow-up

- Archive after `m4-session-history`, with `README.md` in the same commit if a line of it changes.
