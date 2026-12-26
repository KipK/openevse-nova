## Context

On a reboot, `controller_rebooted` keeps the target in force in `reboot_resend`, and `pick` sends it before anything else. The core cannot replace it: the link takes no new target before the end of the resync. The permitted current, on the other hand, reaches the link at every turn.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | The core hands the permitted current to the link (`set_console_limits`) at every turn, in `update`, before the link picks a frame | `evse-core` `charger/mod.rs`, `poll_transmit` |
| F2 | The link already bounds a pause and the release of a boot lock by that value (`effective_cap_a`, floor 6 A) | `reconcile.rs`, `pause_applied_a` |
| F3 | `pick` is called again for each attempt, so it sees the value of the turn that sends | `schedule` |
| F4 | A rebooted controller is at its stored maximum (32 A) until it runs a `$SC` | `rapi-link` spec |
| F5 | A retry of the re-send is already at most 6 A | `attempt_failed` |
| F6 | Trial of the fix, then reverted: `$SC 6 V` leaves first, the `rapi` tests pass, two `evse-core` tests fail, both expecting `SC 32 V` first [L1] | diagnosis of 2026-12-26 |

## Goals / Non-Goals

**Goals:** no `$SC` above the permitted current of the turn that sends it (6 A at least), reboots included.

**Non-Goals:** the 2 s before the retry when the re-sent `$SC` itself is lost. A pause decided in that same turn without a lower permitted current (mode Off, user pause, session limit, schedule, firmware update): the old target, within every cap, is re-sent, and `$FS` waits for the resync, as today. The core cannot tell this pause from the one that every reboot causes (heartbeat unavailable).

## Decisions

### D1 Bound the re-send where it is picked

In `pick`, a run target of `reboot_resend` is sent at `min(target, max(permitted, 6 A))`. Bounding it in `controller_rebooted` would be too early: the new cap is computed after the bytes that show the reboot. Dropping the re-send and waiting for the resync would leave the controller at 32 A for longer.

`Op::RebootResend` carries the bounded value, so the reply is judged against what was sent.

### D2 Without a permitted current, as today

Before its first turn the core has given neither a permitted current nor a target, and the link sends 6 A. A direct user of the link that gives no permitted current (`link_host.rs`, some tests) keeps today's behaviour. No default is invented.

## Failure modes

| Failure | Result |
|---|---|
| Re-sent `$SC` lost, or its reply | retry at 6 A or less after 2 s, as today |
| A later frame of the resync lost | the controller holds the bounded value, instead of the old target: 2 s per lost frame, or until its heartbeat fallback if the link goes down |
| Permitted current under 6 A | `$SC 6 V`, then the pause in the resync, as today |
| Permitted current risen in that turn | the old target is sent; the higher one follows with a target of the core, as today |
| Reboot unseen, or notice lost | same path (`controller_rebooted`), same bound |
| Core stalled (target not fresh) | 6 A at most, as today; the bound can only lower it |
| Link down | the re-send is dropped, as today |
| `$NK n` | n is in force, as today |
| `$NK` without a value | the stored maximum stays until the resync ends; under a pause at the same cap, the `$SC` waits up to 1 s after `$FS` |
| Second reboot during the resync | 6 A at most: the target is not vouched for, as today |
| Nova restarts after the re-send | the controller keeps the bounded value |
| Command or button press in the same turn | see the non-goal |

## Risks / Trade-offs

- [A re-send lower than needed for one resync, when a cap falls for a moment] → the cap was in force: it is the value the core would ask for.
- [A changed RAPI path] → a bound that can only lower a value, safety review, random tests without the exception.
