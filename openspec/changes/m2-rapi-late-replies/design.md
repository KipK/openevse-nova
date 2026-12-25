## Context

| # | Fact | Source |
|---|---|---|
| A1 | `Link::new` sets `next_seq` to 1; one command in flight, a retry takes the next id and leaves at once | `link/mod.rs` l.301, 528-585 [code] |
| A2 | A reply is matched by its id only; `$OK` and `$NK` do not name the command they answer | `rapi_proc.cpp` l.980, `decode.rs` `correlate` [code] |
| A3 | The controller buffers what it receives during its boot and answers it afterwards, in order: a command retried three times gives three refusals in a row, with ids in a row | harness `finish_boot` [code]; how a real UART splits them is not measured |
| A4 | A refused `$GV`, `$GE`, `$GC` or `$GS` of a resync means `Phase::Unsupported` at once; a refused `$GY` or `$SY` means no heartbeat until the next resync | `link/replies.rs` `resync_reply` [code] |
| A5 | Only `$AB` leaves `Phase::Unsupported`. `$AT 00` sets `boot_reported` and nothing else | `link/replies.rs` l.62-98 [code] |
| A6 | A reply that comes with nothing in flight is counted and dropped | `handle_reply` [code] |
| A7 | While synced, three refused `$GS`, 1 s apart, are needed before "unsupported" | `STATE_READ_REFUSALS_FOR_UNSUPPORTED`, `STATE_READ_RETRY_MS` [code] |

## Goals / Non-Goals

**Goals:** a late answer to a frame of an earlier link does not block the charge; a controller that is really unsupported is reported as today, 1 s later.

**Non-goals:** a proof that no late answer is ever matched. That needs ids that never repeat across restarts, so a stored counter: a flash write per start for a case never seen on a real unit.

## Decision

### D1. A refusal during a resync is asked again after 1 s

A first `$NK` with the id of the command keeps the step and marks it refused. Nothing is sent for 1000 ms: the rest of a burst of late answers comes while nothing is in flight and is dropped (A6). Then the same command leaves with a new id. A second refusal of the marked step is final, with today's effects (A4).

- **What clears the mark:** the step completed, a new resync, a controller reboot, `Down`. Nothing else: a timeout, an unreadable `$OK` or a `$NK` without id between the two refusals keeps it, otherwise a controller that alternates them would never be reported (each matched reply resets the count of failures).
- **The time of the repeat** is a deadline of the link (`next_deadline`), which has none during a resync today.
- **A refused `$GV` probe while the link is down** is a matched reply: the link starts its resync at `$GV`, marked, and repeats it after 1000 ms.
- **`$SV` is left out.** Its rule stands (none after a refused one, until the next resync), and its refusal blocks nothing: it turns off one of the checks for lost reboots until then.
- A controller without heartbeat supervision gets one more `$GY` and one more second per resync.

*Not chosen:*
- *A random first id.* It makes the case rarer, not impossible, and brings randomness in a domain crate.
- *A new check of an unsupported controller every 30 s.* It was in the first draft. Both reviews found that leaving that state without a reboot would need changes in `evse-core`: a reboot unseen during the state would end a user pause, and a stop on the controller would be missed. A synced link cannot be misled by late answers either: it would take three of them, 1 s apart (A7).

## Failure modes

| Situation | Result |
|---|---|
| One late refusal, or a burst with ids in a row | Dropped or asked again; the resync goes on, 1 s later |
| Controller that refuses the command each time | Reported unsupported, or without heartbeat, 1 s later than today |
| Refusal, then silence | The usual retries, then `Down`; the mark is cleared |
| `$AB` during the 1 s | Handled at once: re-send at 6 A or less, new resync, mark cleared |
| `$AT 00` during the 1 s | `boot_reported` as today; the repeat is one more frame that the controller buffers |
| Second late refusal, more than 1 s after the first, with the id in flight | Still final. It needs two bursts from two links. Left as it is |

## Risks / Trade-offs

- [A resync lasts 1 s longer after a refusal, with no heartbeat pulse meanwhile] → the controller's timer is 30 s, and no pulse is sent during a resync today either.
- [A late `$OK` can also be matched] → not changed: a payload that does not fit counts as a failed attempt; a control command taken as done too early is corrected by the polls of `$GS` (5 s) and `$GC` (5 s in states 0x02 and 0x03, 30 s otherwise).
- [A local stop can be missed during the wait] → an older hole, 1 s wider: when the link comes back from `Down`, `evse-core` latches a stop on the controller (`$AT FE`) only while the link is down, not while it syncs (`charger/mod.rs` l.1043). It also needs a local wake whose `$AT 03` was lost. A resync step that times out (2 s) has it today. It is a defect of `evse-core`, to be handled on its own.
