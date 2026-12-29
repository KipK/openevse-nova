# Design

## Context

| # | Fact | Source |
|---|---|---|
| F1 | A change of limits, session limit or schedule only is due `LIMIT_WRITE_DELAY_MS` = 30,000 ms after the first unsaved change | `UserWriter::due_ms`, `crates/config/src/manager.rs` |
| F2 | A restart waits for `user_write_due`, which leaves out a write that waits for its delay | `restart_waits_for_user_write`, `crates/api/src/reset.rs` |
| F3 | The meter save before a restart is asked for only when `user_write_pending` is false, and that one counts a write that waits for its delay. The history waits for the decision on the meter | `EnergyFlush::holds`, `history_holds` |
| F4 | A restart after an update uses the same task and the same conditions | `firmware/esp32/src/restart.rs` |

F1 to F3 are shown by four tests of `crates/api/tests/handlers/reset.rs` (`scenario_restart_right_after_a_new_current`, `..._a_lower_current`, `..._a_new_schedule`, `scenario_restart_during_a_charge_right_after_a_new_current`), which fail today for both kinds of restart [L1].

## Decisions

### D1. The restart makes the user write due at once

The restart gives the manager a permission at each of its checks, as `restart_allows_history` does. With it, `due_ms` leaves out the 30,000 ms delay and the 10,000 ms spacing of the modes, and keeps the retry of a failed write; `user_write_due` then counts any pending user write. Condition (3) of the restart waits for it, and F3 solves itself: once the write is done nothing is pending, and the meter is asked for.

- *Wait for the 30 s delay*: rejected, longer than the limit of a requested restart.
- *A shorter delay in normal use*: rejected, more flash wear, and a loss is still possible.
- *Keep the 10,000 ms spacing of the modes*: rejected. The restart would lose a mode the user has set, and F3 would remain in that case. The spacing spares the flash, and a restart is rare.

### D2. Not with less than 5,000 ms left

The permission is given while `RESTART_WRITE_MIN_LEFT_MS` are left, as for the meter and the history, so an Off that arrives during the write is still stored. Without the permission the present rules apply: an Off is due at once.

## Failure modes

| Failure | Behaviour |
|---|---|
| Every write fails, or storage read-only | Tried again every second, while at least 5,000 ms are left; then only an urgent change holds the restart, as today. A requested restart with an unsaved limit is about 5 s later than today, about 55 s after an update |
| Commands keep arriving during the wait | Each one is stored while 5,000 ms are left; the limit of the wait does not move |
| Setting changed with less than 5,000 ms left | Lost, as today; needs a wait already made long by slow storage |
| Factory reset running | No change: only its Off is written |
| Power cut during the wait | As any power cut |

## Risks / Trade-offs

- [The image grows] → a flag and a condition; the size is noted in the tasks.
