## Context

Crate touched: `evse-core` (`Charger::pause_unlocks`). `rapi` keeps its code. Nothing in `firmware/esp32`.

`m2-session-limits` D4b let Nova release the boot lock of a controller that it has put to sleep and that only waits. Every other pause kept the lock, for one reason: "none of them needs to know if the car left". That is no longer true: the controller settings need the lock released (`controller-settings`), a remote start and the vehicle wake need to see the car, and the owner expects it.

### Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$SB` only clears the lock flag. A controller in 0xFE stays in 0xFE; its main loop then runs and reads the pilot. | `rapi_proc.cpp` l.488, `J1772EvseController.h` l.453, `main.cpp` l.2507; probe 0.3 of `m2-session-limits` [L2] |
| F2 | In 0x00 `$SB` starts a charge if a car is there. | same, `m2-session-limits` D4c |
| F3 | Under a pause target the link sends `$FS` until one is accepted in this controller boot, also to a controller already asleep. Under a held run target it sends neither `$FS` nor `$SB`. | `reconcile_pause`, `run_applied`, `boot_lock_release` |
| F3b | An external stop closes no gate. With every gate open the core asks for a held run, not for a pause: the lock stays, asleep or in 0x00, for 30 min and more. | `Charger::evaluate`; found by both design reviews [L1] |
| F4 | Under a pause the link sends `$SB` only with: that `$FS` accepted, 0xFE and the lock read by a `$GS` at most 1000 ms old, delay timer flag 0x1000 off, heartbeat verified, voltage checked, current at or below the cap, no console frame since. | `Link::pause_applied_a`, `boot_lock_release` |
| F5 | While the lock is shown, a controller setting is refused with `controller_state_unknown`, but for turning off the cable detection, the self-test, the ground or temperature check, or the lock. | `ends_own_fault`, `rapi` `installer.rs` |
| F6 | The owner's sequence, on the PC: Off, controller restart, Nova restart, Normal with a badge required. The lock is still there 10 min later. Without the restart of Nova, leaving Off releases it. | reproduction of 2026-12-29 [L1] |
| F7 | The test charger showed the lock and an external stop hours after the sequence. | `$GS` `fe 0 00 4200`, 2026-12-29, read by the console on the unit |

### Probe (2026-12-29) [L1]

The condition of D1 was tried on the whole `evse-core` suite, with the judge of the tests set to the new rule. 41 of the 60 tests that first failed then passed. The other 19 were read one by one:

- they assert the old rule (the lock stays, or `$SB` counted as a wake) in the tests listed in task 1.2;
- `charger_voltage_differential` and `charger_health` write the state or the settings of the model by hand, without a transition, so the judge cannot follow them: the model is corrected, not the code.

No case showed a sleeping controller woken by `$SB`. The architect then tried D1 with D1b: the two cases of F3b are released, stay "paused externally", and a resume sends one `$FE`.

## Goals / Non-Goals

**Goals:** the lock released once the minimum off time has passed (30 s after the start of Nova at most, a few seconds when the controller alone restarts asleep), in every pause that Nova controls; no charge, no resume and no lost stop by it.

**Non-Goals:** taking an external stop over; releasing a controller that is awake; a new text or API field.

## Decisions

### D1. The rule names what keeps the lock, no longer what releases it

`pause_unlocks()` is true when:

1. none of these gates is closed: controller fault (a stale reading included), heartbeat unavailable, unsupported controller, installer configuration invalid, firmware update;
2. Nova owns the button, or there is none (`no_local_press()`);
3. the minimum off time has passed.

The conditions "only waits", `nova_paused`, "no user pause" and "no external stop" go. What they protected is held by F1 (the stop goes on) and F3/F4 (the sleep is Nova's own `$FS`, read back).

- *Why these gates stay:* with the first four Nova does not know the state or the limits of what it would release; `config` forbids it for the installer record. An update ends in minutes with a restart of Nova, which could not pause again meanwhile; the lock is released after it.
- *Why the button stays:* a press on a controller whose button Nova does not control wakes it. With the lock that press starts nothing.
- *Why the 30 s stay:* they cost the user nothing noticeable, and `charge-control` asks them for every release under a pause.
- *Alternative, end the external stop when Nova starts after a controller restart:* a stop made at the charger would be undone by a restart. Rejected.
- *Alternative, accept the settings with the lock shown:* it hides the symptom for the settings only; the car stays unseen.
- *Alternative, a better text on the page:* same, and the owner asked for the release.

### D1b. An external stop under the lock is asked for as a pause

`evaluate()` asks for `Pause`, no longer for a held run, while an external stop is latched, the controller shows its lock and `no_local_press()`. This gives the `$FS` that a release needs, also in 0x00. Once the lock is released it asks for the held run again, as today, so "Local resume ends the stop" and the changes of current are untouched.

- *Alternative, allow `$SB` under a held run in the link:* in 0x00 it would start the charge (F2). Rejected.

### D2. The release is not a resume

It must not clear the external stop, the user pause, the mode, the undo of the button or a pending decision. It does not today for the waits (D4b); the tests now assert it for each pause.

It has one wanted effect on the hand-over: a pause of Nova's own that follows a controller restart (load shedding) now ends unlocked, so it can be handed over to the next run, by the present rules. An external stop, a user pause and Off are still never offered.

### D3. The specs say "an `$SB` that ends the pause"

The scenarios that forbid `$SB` during a stop were written when every `$SB` was a start. `charge-control` already uses "an `$SB` that ends a pause" for its invariant; the others take the same words, defined once: any `$SB` that is not the release under "The boot lock does not outlast a pause".

## Invariant

INV9 of `m2-session-limits`, widened: `$SB` leaves for a pause target only when 0xFE was read at most 1000 ms before, since the last accepted `$FS` of this controller boot, with the delay timer off, none of the gates of D1 closed and no foreign button. It is never a start: no `$FE` follows it but by the resume rules; the external stop, the user pause and Off are the same before and after.

## Failure modes

| Step | Error | Power cut | Restart of Nova | Concurrent request | Stale or lost input |
|---|---|---|---|---|---|
| Pause under the lock, `$FS` | Lost: sent again | Both start again: same rule, about 30 s later | An external stop is latched, `$FS` sent (D1b), lock released about 30 s after the start | Resume before the release: the usual start (`$SC`, `$SB`, `$FE`) | No `$GS`: gate "fault" closed, the lock stays |
| Off time running | n/a | Starts again | Starts again | A setting written now: 409, "try again in a moment", true for 30 s | n/a |
| `$SB` | `$OK 1` (fault): reported, retried after the fault, as today. No answer: sent again after a new reading, at most 3 times | Lock back at the next boot, released again | Released or not, the next run reads which | Off or Pause chosen in the same instant: the pause goes on, the release too | Reading older than 1000 ms: no `$SB` before the next one |
| After the release | Controller wakes by itself: as in any pause, `$FS` within 1000 ms; an external stop ends, as today ("Local resume ends the stop") | As above | Found asleep, unlocked, no note: "paused externally", as today | Resume: `$SC`, `$FE` | Nova dead: heartbeat, 6 A, as in any pause |

## Risks / Trade-offs

- **R1. A reset that Nova does not see, in the last second before `$SB`.** The controller is then in 0x00 and `$SB` starts a charge (F2). It needs all of these: a full controller boot within 1000 ms of the last `$GS`, Nova stalled for more than 400 ms at that moment, and both boot notices lost. A reset after the `$SC` that goes right before loses the `$SB`: the controller opens its serial port only after 400 ms. Accepted in D4b for the waits; it now exists for every pause:
  - *Current:* the cap of the pause, 6 A at least (`$SC` answered at most 50 ms before). In Off that can be the user's limit.
  - *Off, user pause, load shedding:* Nova sends `$FS` at the first awake reading, 5 s at most, about 7 s if a `$GS` is lost; the relay opens up to 3 s later.
  - *External stop:* the awake reading ends the stop, as for any local resume. With every gate open the charge goes on; with a gate closed it is paused, then resumes by itself. The person's stop is lost.
- **R2. What still keeps the lock until a resume:** the delay timer of the controller on, a button that Nova does not control, a `$SB` refused with `$NK`, a controller disabled (0xFF) by something else than Nova. Same as today; the guides already say to clear the timer.
- **R3. The lock is released in Off for a person who works on the charger.** The controller still sleeps, relay open, exactly as in Off without a reboot. Off was never an isolation.

## Migration Plan

None: no record, no API change. An older image simply keeps the lock again.
