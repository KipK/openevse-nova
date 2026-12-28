# Design

## Context

See proposal.md for the motivation. `restart.rs` waits until six conditions are clear, checked every 10 ms, then flushes the log, checks again and resets. `api::reset::SettleWait` owns the limit. `EnergyFlush` decides on the meter save and permits the history steps.

| # | Fact | Source |
|---|---|---|
| F1 | A requested restart gives up after `RESTART_WAIT_MS` = 2,000 ms; an unattended one, and any restart after an update has switched, after 60,000 ms | `crates/api/src/reset.rs` |
| F2 | A collecting store takes about 0.6 s; with a low heap it took 3,287 ms on the v3.0 board | `m1-firmware-integration` D8, `m2-phases-energy-meter` A11 |
| F3 | A change of mode is stored within 1,000 ms, or 5,000 ms with a low heap, a store in flight included | `config` spec |
| F4 | A plain Off is stored 210 to 230 ms after its POST on the v3.0 board; a failed write is tried again after 1,000 ms | `m1-firmware-integration` D8, `manager.rs` |
| F5 | The meter save is skipped with less than 1,400 ms left or when the last store took more than 700 ms; a history step needs 1,400 ms | `EnergyFlush::holds`, `history_holds` |

F1 and F3 contradict each other: with a low heap, an Off answered just before a restart may need 5,000 ms and gets 2,000.

## Goals / Non-Goals

**Goals:** no write that can succeed is cut by a requested restart; one rule for the optional writes; fewer constants.

**Non-Goals:** new conditions, a new kind of restart, a change of the 60 s wait.

## Decisions

### D1. The limit is 10,000 ms

`RESTART_WAIT_MS` = 10,000. It covers a store in flight at its worst (3.3 s), then an Off within its 5 s bound, with 1.7 s left. The checks stay 10 ms apart, so a settled restart takes the time it takes today.

- *No limit*: rejected. With a failed storage the user write stays due for ever, and the restart is what the user tries then.
- *60 s for every restart*: rejected. A user who asked for a restart and sees nothing for a minute cuts the power.
- *A limit that starts again at each write*: rejected. Commands that keep arriving would hold the restart, and a second limit would be needed.

### D2. An optional write starts only with 5,000 ms left

`ENERGY_FLUSH_MIN_LEFT_MS` (renamed `RESTART_WRITE_MIN_LEFT_MS`) = 5,000, for the meter save and for each history step. An Off may be commanded during such a write and must reach the flash before the reset. The worst case is a meter save that collects with a low heap, 3.3 s, with an Off commanded at its end: that store has just freed a page, so the Off is a plain one, about 0.25 s. One refused call adds 1 s (F4). The sum, about 4.6 s, fits.

### D3. The speed of the last store no longer matters

`ENERGY_FLUSH_SLOW_OP_MS`, `FlushInputs::last_op_ms` and `LAST_OP_MS` go. The rule existed because an Off behind a slow meter save did not fit in 2,000 ms; D2 covers that case. Read-only storage still skips the save.

## Failure modes

| Failure | Behaviour |
|---|---|
| Every write fails, a user write is due | Tried again every second, then a restart at 10,000 ms with the last stored values, as today at 2,000 ms |
| Storage read-only | No meter save, no history step; the rest as today |
| The `config` task is stuck | Restart at 10,000 ms; the watchdog acts as today if a core stops |
| Optional write with less than 5,000 ms left | Not asked for by the restart (one asked for earlier, or a periodic meter save, can still start behind another store, as before): at most 300 s of energy lost; a session whose close was not saved closes again after the restart, one whose close was saved is lost |
| Commands keep arriving during the wait | Each is stored; the limit does not move |
| Factory reset, image mark or controller restart in progress | Holds as today; the limit starts again at their end |
| Power cut during the wait | As any power cut |

## Risks / Trade-offs

- [With a failed storage the user waits 10 s after "Nova is restarting"] → rare, and the storage warning is already shown.
- [L2 tests whose delays sit just above 2,000 ms would pass without testing anything] → the delays that must outlast the limit are raised above 10,000 ms (task 2.1).
- [The bound of 5,000 ms is provisional in `config`] → D2 rests on the measured 3,287 ms, not on that bound alone.
