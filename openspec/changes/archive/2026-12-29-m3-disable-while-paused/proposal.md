## Why

After a long pause, some vehicles do not start again when the current is offered: they have fallen asleep. Their drivers have to unplug, press the key or restart the charger. Users of the upstream firmware report two remedies (design, "Reports"): switching the control pilot off for some seconds and offering the charge again, and charging for some seconds right after the plug-in so that the vehicle does not fall asleep.

## What Changes

Two options, both **off by default**, on the Vehicle page:

- **Wake the vehicle if it does not start.** Nova starts a charge exactly as today. If the vehicle asks for nothing during 60 s, Nova pauses, switches the charger off for 10 s (`$FD`) and starts again. If that fails too, it tries once more with 30 s. After that it stops trying, and the Charge screen says that the vehicle asks for no current.
- **Short charge at plug-in.** When a vehicle arrives while Nova waits for the sun or for a slot, it charges for 30 s at 8 A at most, then waits as today.

The durations are fixed: together they cover every one that users reported.

## Out of scope

- A charger switched off for the whole pause, as upstream does (design, D1).
- A switch-off before every restart: vehicles that start by themselves never see one.
- A list of vehicle models, settings for the durations, manufacturer interfaces.
- Waking a vehicle that a charge stopped by itself: it is most likely full.
- Any change while the options are off. A controller that something else disabled is left alone, as today.

## Capabilities

### New Capabilities

- `vehicle-wake`: both options, when a try starts and ends, the switch-off, the short charge, and what is shown.

### Modified Capabilities

- `rapi-link`: `$FD` becomes possible, under strict conditions.
- `charge-control`: a switch-off by Nova is a resume in progress, not "disabled"; the 8 A of the short charge.
- `boost`: accepted during a switch-off.
- `solar-divert`, `charge-schedule`: the short charge is the exception to their waits.
- `local-api`: the two options, and the state of the wake.
- `web-ui`: the two options, and what the Charge screen says.

## Safety impact

This touches the resume, a sensitive part of Nova. The controller alone still closes the relay, after its own checks.

- `$FD` opens a closed relay at once, under load. It is sent only right after a reading that shows the controller asleep with its relay open.
- `$FE` keeps every rule of today: gates, minimum off time, current set again just before.
- The short charge passes over two waits only, for the sun and for the schedule. Mode Off, a user pause, an external stop, load shedding, a session limit and every protection still hold.
- A charger must not stay off by accident: every way out of the switch-off ends in a charge or in an ordinary pause (design, "Failure modes").
- `safety-reviewer` before the implementation and on the diff.

## Verification

No vehicle that needs this is available. The change is verified on the host, in the emulator and on the test charger without a vehicle, then released with both options off. Whether it wakes a given vehicle is for its users to tell. Until then the texts and the guides promise nothing.

## Impact

`evse-core` (the wake, the short charge, start of Nova, status), `rapi` (one command, reconciliation), `config`, `api`, `web-ui`, guides, README.
