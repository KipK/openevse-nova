# Proposal: m2-cancelled-wake-keeps-external-stop

## Why

The safety re-check of `m2-ota-not-while-charging` (task 8.3, D5 rule 6 "Residual") found a pre-existing gap in charge-control (severity LOW). The user resumes an external stop. Nova takes the `$FE`, and that clears the "this resume ended an external stop" mark. The `$FE` then gets no final answer (timeout or bare `$NK`, outcome Unconfirmed). If a gate closes before the link sends `$FE` again, the cancelled resume latches nothing. The gate's `$FS` is then accepted while the controller sleeps, so Nova records the sleep as its own pause. Later sleeping readings change nothing. The external stop is now attributed to Nova:

- when the gate reopens, Nova resumes it with `$FE` after the dwell, with no resume decision;
- a firmware update can write the hand-over note for it (D5 rule 4: `paused_by == Nova(Gate)`).

## What Changes

- A resume decision that ended an external stop, cancelled before its `$FE` got a final answer (`$OK` or `$NK`), latches the external stop again. Today that happens only when the `$FE` was not yet taken. Cancelling causes: a closing gate, mode Off, a pause.
- An active state reading still ends the stop. So when the lost `$FE` did wake the controller, the next reading shows it active and clears the latch.
- The proptest oracle of `charger_invariants` changes: a decision that ended a stop no longer authorises a later `$FE` once a closing gate or a pause has dropped it, whether or not its `$FE` was taken. A seed that reproduces the bug is recorded.

## Out of scope

- Link retry policy for an unconfirmed `$FE`. It is unchanged.
- An automatic resume of Nova's own pause (no external stop involved). It is unchanged.
- The hand-over note rules of `m2-ota-not-while-charging`. They are unchanged, and this fix removes one way for the note to see a wrong `Nova(Gate)`.

## Capabilities

### New Capabilities
None.

### Modified Capabilities
- `charge-control`: adds the requirement "A resume cancelled without a final answer keeps the external stop". It extends the rule of "Off then Normal is a resume" ("cancelled before its `$FE` is sent") to the whole time before the `$FE` gets a final answer. Modifies "A sleep reported while the link is down is external": without the `$AT FE`, a resume accepted during a cut no longer stands, because the gate the cut closes cancels it (design D3).

## Impact

- `crates/evse-core/src/charger/run_state.rs`: the `resume_ends_stop` bookkeeping (`wake_sent`, `resume_answered`) and its unit test.
- `crates/evse-core/tests/charger_run_state.rs`: an L1 reproduction through `Charger`.
- `crates/evse-core/tests/charger_support/mod.rs` and `charger_invariants.*`: the oracle and a regression seed.
- No API, RAPI frame, firmware or UI change.

## Safety impact

This touches RAPI pause and resume attribution (`$FE` after an external stop). The fix only adds a hold: an external stop is latched in more cases. Only an active state reading or a new resume decision ends it, as today. The worst case is conservative: the user must resume a stop that Nova could have resumed itself. That happens when the lost `$FE` did wake the controller and the gate's `$FS` put it back to sleep before any reading. `safety-reviewer` reviews the diff before archive.
