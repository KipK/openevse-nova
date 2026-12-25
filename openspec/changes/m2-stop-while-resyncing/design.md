## Context

| # | Fact | Source |
|---|---|---|
| A1 | `observe` calls `sleep_reported_while_down` for a 0xFE reading only if the link health is `Down` | `charger/mod.rs` l.1043, 1098 [code] |
| A2 | The first answered probe turns `Down` into `Syncing`; the `$GS` that ends the resync is read when the health is already `Up`, or with the event of a detected reboot. A synced link never resyncs without a reboot event | `rapi` `link/replies.rs` `resync_reply`, `link/mod.rs` `controller_rebooted` [code] |
| A3 | So a state read while `Syncing` comes from an unsolicited `$AT`, except the `$GS` that shows a reboot | same; `observe_state` has two callers [code] |
| A4 | The controller sends `$AT` when its state, pilot, capacity or one of the flags of `ECVF_CHANGED_TEST` differs from the last one sent. Asleep, `Update()` returns before the heartbeat fallback and the temperature check, so the capacity does not move; "relay closed" is not one of those flags | `rapi_proc.cpp` l.1192-1229, `J1772EvseController.cpp` l.1480-1546, 2104, `J1772EvseController.h` l.125 [code]; the same at the commit of version 8.2.3 (safety review) |
| A5 | No command of a resync changes one of them, but each command ends with a check that sends a change not reported yet (`rapi_proc.cpp` l.952). Asleep, two changes wait for it: a plug change while the relay is still closed (up to 3 s after the sleep), and a current set in the charger's menu | `rapi_proc.cpp`, `J1772EvseController.cpp` l.1480-1540, `main.cpp` `MaxCurrentMenu` [code] |
| A6 | Asleep with the relay open, a vehicle plugged or unplugged sends an `$AT FE` at once | `J1772EvseController.cpp` l.1529-1538 [code] |
| A7 | D5 of `m1-charge-control` limits the rule to `Down` because the `$SC` of a resync, sent to a sleeping controller, gets an `$AT FE` after its reply. A resync sends `$SC`, and `$FS`, only as the re-send after a reboot | `link/mod.rs` `reboot_resend` [code] |

From A4 to A7: until a reboot is handled, an `$AT FE` over a known 0xFE after a cut means a local change or a vehicle, never an echo of Nova's own pause, except a `$FS` still unsettled at the drop, which the present rule covers.

## Decision

### D1. The cut lasts until the link is synced or a reboot is handled

`RunLatches` keeps "the link went down and has not come back" (one new flag): set by `link_cut`, cleared by `controller_rebooted` and when the health is `Up`. A 0xFE reading while it is set calls `sleep_reported_while_down`, in place of the test of `Down`, which it includes.

- **Order in one `observe` call:** `Down` sets, `ControllerRebooted` clears, health `Up` clears, and only then the reading is tested, after `on_state`. `Down` and a reboot come in the same call when the link went down in `Charger::request_energy_read`, which observes nothing, and `$AB` is the next input: the reboot is the later one, so it must clear what `Down` set. Tested before the clearing, the `$GS` that ends each resync would turn Nova's pause into an external stop at every link flap.
- **A reboot clears it** (A7): after `$AB` the link sends `$SC 6 V` and Nova's `$FS` again; their `$AT FE` are not local stops, and the ordinary rules decide.
- **The first resync after Nova's start is not one of them:** no cut before it, and its first reading already counts as external, or as the hand-over's.
- **The unsettled `$FS`** (pending or unconfirmed at the drop) keeps its exception, unchanged.

*Not chosen:*
- *Every `$AT FE` over 0xFE, link up included.* A vehicle plugged in during a solar or schedule pause sends one (A6): it would block the charge until a Resume.
- *Any `Syncing`.* It would take the `$AT FE` after the re-send of a reboot for a local stop.
- *The present `after_cut`.* It ends at the first reading: Nova's own late `$AT FE` read while down, then an unseen reboot into the boot lock and a press that sleeps it during the resync, would be missed if a second press, with nothing on the wire, wakes the controller before the `$GS`. Without that press the ordinary rules latch the stop.

## Failure modes

| Situation | Result |
|---|---|
| Local stop during the resync after a cut, the wake before it unseen; also during the 1 s after a refusal, or a command without answer | External stop: only a resume decision ends it |
| The same with Nova's `$FS` unsettled at the drop | Still taken for Nova's pause, so Nova can resume over it: the residual of `m1-charge-control` D5, not changed here |
| Vehicle plugged or unplugged during that resync, controller paused by Nova | External stop although nobody stopped: the user has to press Resume. The owner accepted it for a link that is down (2026-12-10); this adds the time of the resync, about a second per cut |
| Vehicle plugged or unplugged within 3 s of a pause, or a current set in the charger's menu, just before or during the cut | The first probe brings the `$AT FE` (A5): the same false external stop |
| Resync that fails, link down again | Still the same cut |
| Resync that ends "unsupported" | Still the cut: a sleep reported then is external; only `$AB` leaves that state |
| `$AT 00` and `$AB` during the resync | The cut is over; the `$FS` sent again is Nova's pause |
| `$AB` with its `$AT 00` lost | The cut is over; the sleep after it is external, as today ("External stops are respected") |
| Resume accepted before or during the resync | A sleep reported cancels it, as while the link is down |
| Nova restarted during the resync | No cut is known; the first reading decides, as at every start |
| `$AT FE` corrupted, or the wake and the stop both lost | Not seen, as today |
| Link flap without any `$AT` | Nothing changes: Nova's pause stays Nova's |

## Risks / Trade-offs

- [A cut not declared down yet, or too short for it (3 failed attempts, about 6 s), can still hide a wake] → as any lost line while the link is up: the poll of `$GS` (5 s) shows the wake if it lasts. Not changed here.
- [A press between `$AB` and the answer to the `$FS` sent again is taken for Nova's; so is a later stop in that resync if the wake before it was lost] → the same as for a reboot without a cut. Not changed here.
