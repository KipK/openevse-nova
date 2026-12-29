## Why

After its own restart, the controller waits behind a boot lock until Nova releases it. Nova releases it during a pause only when that pause waits for a badge, the sun, the schedule or a reached limit. In Off, during a user pause, a load shedding stop or an external stop, the lock stays for as long as the pause lasts.

On the test charger (2026-12-29) the owner restarted the controller, then Nova. Nova found the controller asleep, took it for an external stop and kept the lock. Since then the page Electrical installation answered "The charger is not ready. Try again in a moment", for hours, and a car plugged in was not seen. Only a power cut, a badge or a resume ended it.

Owner's rule: Nova always releases the boot lock as soon as the controller is ready.

## What Changes

- Nova releases the boot lock during **every** pause that it controls, by the way it already uses for a wait: `$FS` first, the sleep read back, then `$SB`. The controller sleeps on, sees the vehicle, and accepts its settings.
- The release ends nothing: an external stop, a user pause and Off stay as they are, and only a resume starts a charge.
- It comes after the minimum off time, about 30 s after the start of Nova or of the controller, as today for a wait.
- The lock still stays when Nova cannot trust its own view: state reading stale or fault, heartbeat not available, unsupported controller, unreadable installer record, firmware update in progress, a front button that Nova does not control, or the controller's own delay timer on.

## Out of scope

- The conditions of the link for a release (`rapi` crate): unchanged.
- A release to a controller that is not asleep: still only for a charge that may start.
- A controller found asleep at Nova's start stays "paused externally": a resume is still needed.
- The texts of the web UI: "try again in a moment" becomes true.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `charge-control`: the boot lock does not outlast a pause; the stops forbid only an `$SB` that ends them.
- `load-shedding`, `charge-schedule`, `config`: same precision.
- `controller-settings`: settings can be written again after a controller restart in Off.

## Safety impact

The boot lock keeps a rebooted controller from charging before Nova is ready. Nova now removes it in more pauses, never before the controller sleeps by Nova's own `$FS`, read back at most 1 s earlier. `$SB` wakes no sleeping controller. After it, the pause is the same as any pause without a reboot: a wake is paused again within 1 s, and the heartbeat applies if Nova stops. One rare case, already accepted for the waits, now also exists in Off and the other pauses (design, R1).

## Impact

`crates/evse-core` (one condition), its tests, the tests of the emulated chain. No API, storage or UI change.
