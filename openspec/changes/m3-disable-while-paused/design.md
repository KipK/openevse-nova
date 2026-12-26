## Context

Today `$FD` is never sent and 0xFF belongs to somebody else. `run_state.rs` owns pauses, external stops and wakes.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$FS` leaves the vehicle up to 3 s to stop, then opens the relay | `Update`, sleeping branch |
| F2 | `$FD` opens the relay **at once**, under load if there is one, and sets the pilot to -12 V | `Disable()` |
| F3 | `$FE` wakes from both states | `Enable()` |
| F4 | In state 0xFF the controller stops its cycle there: no pilot reading, so its "vehicle connected" flag is frozen | `Update`, first lines |
| F5 | `$GS` carries the relay flag (0x0040) and the vehicle flag (0x0100) | `J1772EvseController.h` |
| F6 | On the Wi-Fi builds of 9.0 the front button does nothing, so it cannot wake a disabled controller | `BTN_MENU` left out |
| F7 | The hand-over of a pause across a restart needs a button that Nova owns, which F6 excludes, until `m3-restart-without-button`; a power cut or a crash before the pause is confirmed leaves no note in any case | `charge-control` |

## Goals / Non-Goals

**Goals:** the option, with the ordinary pause unchanged under it. **Non-Goals:** a faster stop; knowing that a vehicle was swapped during the pause.

## Decisions

### D1 A stage added after the pause
Sleep, relay open, then disable. The first two are today's code. If the third never comes, the result is an ordinary pause. The alternative, `$FD` alone, breaks the relay's load (F2).

### D2 Only with a vehicle connected
Without one, the controller must stay able to see a plug-in (F4).

### D3 Ownership follows the `$FS` rules
Accepted or unconfirmed in this controller boot makes 0xFF ours. A reboot ends it: the controller starts awake.

### D4 A user can always wake it
After a crash, no note may exist (F7), and no button helps (F6). Refusing a resume with `controller_disabled`, as today, would leave a power cut as the only way out. So with the option on, an explicit action wakes 0xFF whoever caused it. Automatic decisions do not: the safe side is off.

### D5 The session stays open
Frozen presence is reported as null. A different vehicle plugged in meanwhile continues the session: accepted and documented, since nothing can tell.

### D6 Every pause of Nova
User, mode Off, schedule, sun, shedding, limit. A vehicle that needs it needs it for all.

## Failure modes

| Failure | Result |
|---|---|
| `$FD` or its reply lost | read `$GS`; send again only if still 0xFE with the relay open, at most once per 1000 ms |
| Link down while disabled | the controller stays off; no heartbeat fallback is needed since the relay is open |
| Controller reboot | awake, then paused again as today, then disabled |
| Nova restart, planned or not | relay stays open; D4 |
| `$FE` refused | the rules of a refused resume, as today |
| A cap falls during the pause | `$SC` lowered as today; to check on hardware in state 0xFF |
| Relay flag stuck closed | never disabled: ordinary pause, and the controller's own stuck relay check |

## Risks / Trade-offs

- [A charge that does not start again after a night restart of Nova] → the option is off by default, the text says so, and a planned restart leaves the controller asleep, not disabled, first.
- [Some vehicles report an error on -12 V] → an option for those that need it, not a default.
- [Complex safety core] → last of the M3 changes; implemented by a `senior-dev`.

## Open Questions

- Which vehicles need it: collected from testers, no effect on this design.
