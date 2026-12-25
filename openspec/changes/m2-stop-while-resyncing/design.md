## Context

| # | Fact | Source |
|---|---|---|
| A1 | `observe` calls `sleep_reported_while_down` for a 0xFE reading only if the link health is `Down` | `charger/mod.rs` l.1043, 1098 [code] |
| A2 | The first answered probe turns `Down` into `Syncing`; the `$GS` that ends the resync is read when the health is already `Up`, or with the event of a detected reboot | `rapi` `link/replies.rs` `resync_reply`, `Step::Gs` [code] |
| A3 | So a state read while `Syncing` comes from an unsolicited `$AT`, except the `$GS` that shows a reboot | same; `observe_state` has two callers [code] |
| A4 | The controller sends `$AT` when its state, pilot, capacity or one of the flags of `ECVF_CHANGED_TEST` differs from the last one sent. Asleep, `Update()` returns before the heartbeat fallback and the temperature check, so the capacity does not move; "relay closed" is not one of those flags | `rapi_proc.cpp` l.1192-1229, `J1772EvseController.cpp` l.1480-1546, 2104, `J1772EvseController.h` l.125 [code, v9] |
| A5 | No command of a resync (`$GV $GY $SY $SV $GE $GC $GS`) changes one of them | `rapi_proc.cpp` [code] |
| A6 | Asleep, a vehicle plugged or unplugged also sends an `$AT FE` | `J1772EvseController.cpp` l.1529-1538 [code] |

From A4 to A6: during that resync an `$AT FE` over a known 0xFE means a local change, never an echo of Nova's own pause, except a `$FS` still unsettled at the drop, which the present rule covers.

## Decision

### D1. The cut lasts until the link is synced or a reboot is handled

The observer keeps "the link went down and has not come back": set by `LinkEvent::Down`, cleared when the health is `Up` or by `LinkEvent::ControllerRebooted`. A 0xFE reading while it is set calls `sleep_reported_while_down`, in place of the test of `Down`, which it includes.

- **A reboot clears it.** After `$AB` the link sends Nova's `$FS` again; its `$AT FE` is Nova's pause and the ordinary rules decide.
- **The first resync after Nova's start is not one of them:** no cut before it, and its first reading already counts as external, or as the hand-over's.
- **The unsettled `$FS`** (pending or unconfirmed at the drop) keeps its exception, unchanged.

*Not chosen:*
- *Every `$AT FE` over 0xFE, link up included.* A vehicle plugged in during a solar or schedule pause sends one (A6): it would block the charge until a Resume.
- *Any `Syncing`.* It would take the `$AT FE` of the `$FS` sent again after `$AB` for a local stop.

## Failure modes

| Situation | Result |
|---|---|
| Local stop during the resync after a cut, the wake before it unseen | External stop; only a resume decision ends it |
| Same during a wait of 1 s after a refusal, or a resync command without answer | Same |
| Vehicle plugged or unplugged during that resync, controller paused by Nova | External stop although nobody stopped: the user has to press Resume. Same as while the link is down; about a second per cut |
| Resync that fails, link down again | Still the same cut |
| Resync that ends "unsupported" | Still the cut: a sleep reported then is external; only `$AB` leaves that state |
| `$AB` or a lost reboot found during the resync | The cut is over; the rules of a reboot apply |
| Link flap without any `$AT` | Nothing changes: Nova's pause stays Nova's |

## Risks / Trade-offs

- [A cut too short to be declared down (fewer than 3 failed attempts) can still hide a wake] → as any single lost line while the link is up: the poll of `$GS` (5 s) shows the wake if it lasts. Not changed here.
- [v8.2.3 could send `$AT` in other cases than v9] → the rule has applied while the link is down since M1, on both; the bench units run v8.2.3.
