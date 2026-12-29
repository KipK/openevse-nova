## Why

Nova calls "paused externally" any sleep of the controller that it cannot explain. Today the front button is Nova's, and controller firmware 9.x has none: what remains is mostly Nova's own pause, forgotten at its restart. This unknown author costs a lot:

- On the test charger (2026-12-29) the controller, then Nova were restarted in Off. Nova saw an external stop and kept the controller's boot lock for hours: settings refused, a plugged car not seen.
- Leaving Off has another effect when Nova restarted in between.
- Several rules exist only to bring the external stop back.

Owner's rules (2026-12-29): Nova always has the control, the controller executes; and Nova always releases the boot lock as soon as the controller is ready.

## What Changes

- **BREAKING (API not published yet)**: the external stop goes away, in the state, the API (`paused_by: external`), the web page and the display.
- A sleep that Nova cannot explain is Nova's own pause, held like a user pause: Resume, leaving Off, a badge, a Boost or choosing Solar or Scheduled ends it. Nothing starts by itself. In Off it is simply Off.
- A resume is final: if a gate closes before the start, Nova's own pause goes on, and the charge starts once the gate is open.
- Nova releases the boot lock during **every** pause, by the way it already uses for a wait: `$FS`, the sleep read back, then `$SB`, once the minimum off time has passed. No charge starts by it.
- The lock stays only when Nova cannot trust its view: fault or stale state, heartbeat not available, unsupported controller, unreadable installer record, firmware update, a button that Nova does not control, or the controller's own delay timer on.

## Out of scope

- The `rapi` crate: its conditions for a release are unchanged.
- Older controllers that keep their button: a press still stops and starts the charge.
- The controller's own delay timer as a way to charge: Nova pauses it again. Nova has its schedule.
- Storing the user pause across a power cut: unchanged, it is lost.
- The Lovelace card, in its own repository: its `external` text becomes unused.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

`charge-control`, `charge-schedule`, `load-shedding`, `solar-divert`, `session-limits`, `boost`, `rfid-access`, `mqtt`, `firmware-update`, `debug-console`, `config`, `controller-settings`, `rapi-link`.

## Safety impact

Nova still never ends an unexplained sleep by itself. The hold is stronger than before: a controller that wakes from it on its own is paused again, where an external stop ended. `$SB` leaves only to a controller asleep by Nova's own `$FS`, read back at most 1 s earlier, and wakes nothing. One rare case, accepted for the waits, now exists for every pause (design, R1). Two rules get looser on purpose (design, R2).

## Impact

`crates/evse-core` (`run_state.rs`, `mod.rs`, `screen.rs`), `crates/api`, the web UI and its texts, the tests, the guides if they name it. No storage change.
