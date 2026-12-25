## Context

| # | Fact | Source |
|---|---|---|
| A1 | `Link::new` sets `next_seq` to 1; one command in flight, a retry takes the next id | `link/mod.rs` [code] |
| A2 | A reply is matched by its id only; `$OK` and `$NK` do not name the command they answer | `rapi_proc.cpp` l.980, `decode.rs` `correlate` [code] |
| A3 | The controller buffers what it receives during its boot and answers it afterwards, in order | `m1-charge-control`, harness `finish_boot` [code] |
| A4 | A refused `$GV`, `$GE`, `$GC` or `$GS` of a resync means `Phase::Unsupported` at once; a refused `$GY` or `$SY` means no heartbeat until the next resync | `link/replies.rs` `resync_reply` [code] |
| A5 | `Phase::Unsupported` sends nothing and has no deadline: only `$AB` (or an `$AT 00` boot report) leaves it | `link/mod.rs` `pick`, `next_deadline` [code] |
| A6 | While synced, three refused `$GS` in a row are needed before "unsupported" | `STATE_READ_REFUSALS_FOR_UNSUPPORTED` [code] |

## Goals / Non-Goals

**Goals:** a late answer to an old frame never blocks the charge for good; a controller that is really unsupported is still reported as such, without the state flickering.

**Non-goals:** a proof that no late answer is ever matched. That needs ids that never repeat across restarts, so a stored counter: a flash write per start for a case never seen on a real unit.

## Decisions

### D1. A refusal during a resync must be repeated

`resync_reply` keeps "this step was refused once". A first `$NK` with the id of the command keeps the step: the next slot sends the same command with a new id. A second refusal in a row of that step is final, with today's effects (A4). An `$OK`, a change of step, a reboot, `Down` and a new resync clear the mark. The first refusal is a matched reply: as today, it resets the count of failures.

`$SV` is left out. The rule "no `$SV` after a refused one in this controller boot" stands, and its refusal blocks nothing: it only turns off one of the checks for lost reboots.

A controller without heartbeat supervision gets one more `$GY` per resync.

*Not chosen:* a random first id. It makes the case rarer, not impossible, and brings randomness in a domain crate.

### D2. An unsupported controller is checked again

`unsupported()` sets the time of the next probe, 30 s later (`unsupported_recheck_ms`). At that time the link starts a resync from `$GV`, as the `Down` probe does (5 s). 30 s, because each resync sends a `$SV` and two of them are at least 30 s apart, and because a controller that is really unsupported needs no fast answer.

- The link stays `Unsupported` in `health()` until that resync ends: `Synced`, or `Down` when the controller stops answering. The gate stays closed and the page does not flicker. A flag beside the phase holds it.
- `LinkEvent::Unsupported` is emitted when the state starts, not at each check.
- A feature request during a check is refused as "unsupported by controller", as before.
- The resync sends no control command and no pulse. It may send `$SY 30 6` when the controller's settings differ, once: the next `$GY` then reads it back.
- `$AB` and the boot report leave the state at once, as today.

## Risks / Trade-offs

- [A controller that refuses `$GS` only sometimes now comes back to `Synced` between two reports] → it is a new sync generation, so every rule on fresh targets applies, as after a link cut.
- [Several late refusals in a burst could match two ids in a row] → D2 ends the unsupported case within 30 s; for `$GY` it needs two old refused commands whose ids both match, and it lasts until the next resync.
- [A late `$OK` can also be matched] → not changed here: a payload that does not fit counts as a failed attempt, and the polls of `$GS` (5 s) and `$GC` (5 s) correct a control command taken as done too early.
