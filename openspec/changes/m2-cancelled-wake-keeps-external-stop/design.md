# Design: m2-cancelled-wake-keeps-external-stop

## Context

Crate touched: `evse-core` (`no_std`), module `charger::run_state` (`RunLatches`, owned by the `Charger` task). There is no firmware, link or API change.

Today (`run_state.rs`):

- `resume()` sets `resume_ends_stop` when the decision ends an external stop.
- `wake_sent(true)` (Nova's `$FE` taken) clears `resume_ends_stop`. The design note says: "the decision is then in flight, and its outcome rules apply".
- The outcome rules exist only for a **final** answer. `resume_answered` (`$OK` or `$NK`) sets `wake_answered`. The next 0xFE reading then latches the external stop.
- A timeout or a bare `$NK` gives `RunOutcome::Unconfirmed`. That is not a final answer, so no rule applies. The decision (`intent == Resume`) stays, and the link may send `$FE` again.
- `cancel_resume()`, called by a closing gate, mode Off or a new external stop, ends the decision. It re-latches the stop only through `resume_ends_stop`, which is already cleared.
- The gate's `$FS` is then accepted while the controller sleeps. `pause_accepted_while_sleeping` sets `nova_paused`, because `external_stop` is false. From then on the stop is Nova's: when the gate reopens, `$FE` follows after the dwell. And `paused_by` returns `Nova(Gate)`, which lets the OTA hand-over note (`m2-ota-not-while-charging` D5 rule 4) be written.

The unit test `dropped_resume_latches_the_external_stop_again` asserts this gap ("`$FE` taken: its outcome decides"), but for an unconfirmed `$FE` no outcome decides anything.

## Goals / Non-Goals

**Goals:**
- A resume decision that ended an external stop and ends without a final answer for its `$FE` leaves the stop latched. Its ends: a closing gate, Off, a pause.
- No window in which the status reads `Nova(Gate)` for such a stop.

**Non-Goals:**
- The link's retry policy for unconfirmed run commands.
- Nova's automatic resume of its own pause (`nova_paused`, intent `None`). It never sets `resume_ends_stop`, so it is untouched.

## Decisions

### D1. Keep `resume_ends_stop` until a final answer (chosen)

`wake_sent(true)` no longer clears `resume_ends_stop`. `resume_answered` clears it before it cancels the decision. A final answer keeps today's rule: `wake_answered`, and the next 0xFE reading latches the stop. An active state reading clears it, as today. As a result, `cancel_resume`, `pause` and `undo_resume` re-latch the stop when its decision ends unanswered, whether or not the `$FE` was taken.

The invariant stays the same: `resume_ends_stop` implies `intent == Resume`. Every path that ends the intent either takes the flag (`cancel_resume`, `pause`, `undo_resume`) or clears it (`resume_answered`, an active reading).

**Alternatives considered.**
- **Set `wake_answered = true` on such a cancel** (the safety re-check's proposal). The next 0xFE reading would latch the stop. This was rejected for a window: between the cancel and that reading (up to one `$GS` period, 5000 ms), the gate's `$FS` sets `nova_paused` and `paused_by` reads `Nova(Gate)`. The hand-over note could be written in that window if the restart fell into it. D1 has no such window.

  Both options agree in every other case:
  - the lost `$FE` did wake the controller, and an active reading follows: the stop ends;
  - the controller woke, and the gate's `$FS` put it back to sleep before any reading: external stop in both, which is conservative.
- **A separate `wake_taken` flag or a three-state enum.** It would need more state for the same behaviour. Rejected (YAGNI).

### D2. Proptest oracle: a drop removes the decision even after its `$FE`

`ChargerHarness` zeroed `pending_stop_resumes` when a `$FE` was taken, so a decision whose `$FE` was taken stayed authorising forever. That is why `charger_invariants` could not see the gap. From now on, only a closing gate or an accepted pause drops pending decisions, and the button undo works as before. The truth behind this:

- if the controller did wake, `external_stop_truth` resets on the active transition and no authorisation is needed;
- if it did not wake, the spec now requires the stop to be kept.

A regression seed that fails without D1 is recorded in `charger_invariants.proptest-regressions`.

## Risks / Trade-offs

| Failure mode | Behaviour |
|---|---|
| `$FE` times out, the controller did not get it, a gate closes (stale reading, installer config, OTA hold, Off) | The external stop is latched at the cancel. `$FS` is accepted while sleeping, so `nova_paused` stays false. Status "paused externally". No `$FE` without a new decision |
| `$FE` executed, reply lost, a gate closes before any reading | The stop is latched. The next reading (0x01–0x03) clears it. The gate's `$FS` is then Nova's pause, resumed after the dwell |
| `$FE` executed, reply lost, and the gate's `$FS` sleeps the controller before any reading | Conservative: external stop, so the user resumes. The same happens today after a final `$OK` followed by a sleep with no reading in between |
| Link down during the in-flight `$FE`, the state goes stale, the fault gate closes | The stop is latched at the cancel. After the resync, an active reading clears it, and 0xFE keeps it |
| Controller reboot while the decision is pending | Unchanged: the decision stays until a gate closes. A reboot does not cancel it |
| `$FE` answered `$OK` or `$NK` | Unchanged: `wake_answered` decides at the next reading. `resume_answered` clears the flag before cancelling, so a final `$OK` does not re-latch the stop and the "resuming" status stays |

Verification is L1 only: unit tests in `run_state.rs`, a `Charger` reproduction in `charger_run_state.rs`, and the proptest with its seed. Checking a real controller with an injected lost reply is not practical. The logic is host code with no target dependency.
