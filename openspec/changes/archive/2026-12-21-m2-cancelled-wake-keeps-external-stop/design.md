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

### Facts this design relies on

| # | Fact | Evidence (level) |
|---|---|---|
| F1 | The controller answers `$FE` with `rc = 0` whatever its state: a `$NK <id>` to `$FE` is practically unreachable, so the unanswered cases are a timeout (lost frame or reply) and a bare `$NK` (frame not readable) | `../open_evse/firmware/open_evse/rapi_proc.cpp:308-311` (L1, source) |
| F2 | A timeout and a bare `$NK` give `RunOutcome::Unconfirmed`, not a final answer; the scheduler picks again, so the link may send `$FE` again while the decision stands | `crates/rapi/src/link/mod.rs` `attempt_failed` (L1) |
| F3 | The controller sends the reply of a command before the `$AT` that command causes (`RapiSendEvseState` is a no-op inside `processCmd`) | `link_support` `at_events` doc; m1-charge-control D5 (L1) |
| F4 | Every gate, the OTA hold of `m2-ota-not-while-charging` included, is a resolver gate: `Charger::evaluate` cancels the resume decision in the same turn the gate closes, before the gate's `$FS` is handed to the link | `crates/evse-core/src/charger/mod.rs:787-790` (L1); OTA hold wiring on its branch, not re-read here |
| F5 | A cut longer than the state reading's maximum age (15000 ms) closes the fault gate before the link is back | `scenario_gate_blip_does_not_undo_a_local_stop`, `resume_during_a_cut_then_lost_reboot` (L1) |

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

**Effect on a later decision (safety review, low).** `resume_answered` clears the flag of the decision that is current when the answer arrives. If decision A's `$FE` is in flight, a new external stop is latched (it cancels A, re-latching), the user accepts a new `Resume` B, and A's late `$OK` arrives only then, B's end no longer re-latches the stop (the old code did). B is an explicit user resume, so whatever Nova does on its account is authorised, and F3 makes the order (an `$AT` before the reply it follows) practically impossible. Accepted.

### D2. Proptest oracle: a drop removes the decision even after its `$FE`

`ChargerHarness` zeroed `pending_stop_resumes` when a `$FE` was taken, so a decision whose `$FE` was taken stayed authorising forever. That is why `charger_invariants` could not see the gap. From now on, only a closing gate or an accepted pause drops pending decisions, and the button undo works as before. The truth behind this:

- if the controller did wake, `external_stop_truth` resets on the active transition and no authorisation is needed;
- if it did not wake, the spec now requires the stop to be kept.

A regression seed that fails without D1 is recorded in `charger_invariants.proptest-regressions`. It and its named test `regression_lost_fe_then_unseen_reboot_keeps_the_external_stop` fail without D1.

**Limits (safety review, low).** The oracle reads the fake's reply chunks, not what Nova decoded: a reply that an `Op::Garbage` corrupted on the way would count as answered, which errs on the lenient side. No proptest op loses only the `$FE` reply or answers it with a bare `$NK`; those paths are covered by the named L1 scenarios. Adding such an op changes the strategy, so every stored seed would generate a different case: it is left to a separate change that also re-checks the stored seeds.

### D3. A resume accepted during a cut no longer survives an unseen reboot

A consequence of D1, found when the workspace tests ran. Task 6.7 of `m1-charge-control` kept "a resume accepted during a cut survives a reboot" for a controller that comes back awake: the main spec says "without that `$AT FE`, the resume stands and `$SB` is sent". But the cut always closes a gate (stale state reading) before the resync, and that gate cancels the decision. Its `$FE` was lost on the cut line, so it has no final answer. Before this change, the cancel latched nothing, and the resync's `$SB` released the lock only because nothing held it. A controller that came back **asleep** instead got no `$FE` (the decision was gone): the outcome depended on whether the controller rebooted.

With D1 the stop is latched again at the cancel, so both cases agree: no `$SB`, no `$FE`, "paused externally" until a new resume decision. This is also what the oracle demands: seed 90578e2f is exactly this path. The scenario "Sleep reported while the link is down" is modified to match. The delta copies the text of that requirement from `m2-phases-energy-meter` (in flight, which modifies it too), so this change must be archived after that one, or its delta rebased.

**Alternative rejected:** exempt a gate closed by a link cut from the re-latch. This keeps the reboot-dependent outcome above. It also leaves the bug's path open through any gate the cut closes, and the seed shows the oracle flagging it.

## Risks / Trade-offs

| Failure mode | Behaviour |
|---|---|
| `$FE` times out, the controller did not get it, a gate closes (stale reading, installer config, OTA hold, Off) | The external stop is latched at the cancel. `$FS` is accepted while sleeping, so `nova_paused` stays false. Status "paused externally". No `$FE` without a new decision |
| `$FE` executed, reply lost, a gate closes before any reading | The stop is latched. The next reading (0x01–0x03) clears it. The gate's `$FS` is then Nova's pause, resumed after the dwell |
| `$FE` executed, reply lost, and the gate's `$FS` sleeps the controller before any reading | Conservative: external stop, so the user resumes. The same happens today after a final `$OK` followed by a sleep with no reading in between |
| Link down during the in-flight `$FE`, the state goes stale, the fault gate closes | The stop is latched at the cancel. After the resync, an active reading clears it, and 0xFE keeps it. A controller that rebooted unseen into its boot lock (0x00) stays locked until a new resume (D3) |
| Controller reboot while the decision is pending | Unchanged: the decision stays until a gate closes. A reboot does not cancel it |
| Restart request: Nova restarts (or an OTA switch restarts it) while the `$FE` has no answer | The fresh `Charger` reads a sleeping controller first: external stop (Q1). The OTA hold, a gate, cancels the decision first (F4): the stop is latched, `paused_by` is External, so no hand-over note is written (`m2-ota-not-while-charging` D5 rule 4) |
| Power cut (both restart) | As today: the controller loses its sleep (RAM state, A20 of `m2-ota-not-while-charging`); Nova restarts with no latch and the minimum off time from its start |
| Concurrent request: a second `Resume` while the first decision's `$FE` is in flight | No change to the decision: `resume()` with intent already `Resume` keeps `resume_ends_stop` and adds nothing; one decision, one outcome |
| Reordered input: the final `$OK` of the `$FE` arrives after a gate cancelled the decision | The stop stays latched (the flag was taken at the cancel); `resume_answered` finds no decision to end. Only an active reading clears the latch, so a controller that did wake is read active and released from it |
| `$FE` answered `$OK` or `$NK` | Unchanged: `wake_answered` decides at the next reading. `resume_answered` clears the flag before cancelling, so a final `$OK` does not re-latch the stop and the "resuming" status stays |

Verification is L1 only: unit tests in `run_state.rs`, a `Charger` reproduction in `charger_run_state.rs`, and the proptest with its seed. Checking a real controller with an injected lost reply is not practical. The logic is host code with no target dependency.
