# Proposal: m2-pause-across-restart

## Why

**A Nova restart during a pause of Nova's own strands the charge.** A fresh Nova that finds the controller asleep latches an external stop, and only a user ends it. Only an update leaves a hand-over note that avoids this. Load shedding makes gate pauses common, so a crash at night leaves the car uncharged (L3, `m2-load-shedding` R10).

**The minimum off time can be up to 5 s short** (L1, 25.0 s instead of 30 s). A pause or a sleep right after a wake can miss the relay closure.

## What Changes

- The control loop keeps the hand-over note up to date while a confirmed gate pause lasts. It clears it as soon as the pause is no longer only Nova's. This covers panics, watchdog resets and planned restarts.
- Only the control loop sets the note; the network side only clears it.
- The note names the `otadata` entry of the next boot. A unit flashed over USB has entry 1, which its bootloader writes.
- Every boot reads and clears the note first. It accepts it only after a software or watchdog reset, and only if the controller's boot lock shows no reboot.
- A wake whose outcome was not read starts the off time at the next pause or sleep.
- **Behaviour change:** until the first resume after a power cut or controller reboot, a restart, an update included, needs a Resume.

## Out of scope

- A user pause, mode Off or an external stop across a restart: unchanged. The first and the last stay external stops.
- Power cuts and the reset button: no note, as today.
- A new image that crashes and is rolled back: external stop, as today.
- Keeping load shedding readings or caps across a restart.
- Any flash write.

## Capabilities

### New Capabilities
None.

### Modified Capabilities
- `charge-control`: whose pause a sleeping controller is at Nova's start; when the off time starts.
- `firmware-update`: the hand-over note's rules (when it is set and cleared, what it names, which boots accept it).
- `load-shedding`: after a restart with the fallback `min`, a shedding pause can end without a reading.

## Impact

- `crates/evse-core` (`run_state.rs`, `charger/mod.rs`), `crates/api` (`handover.rs`, `queue.rs`).
- `firmware/esp32`: `handover_note.rs`, `control.rs`, `restart.rs`, `ota.rs`, `command_path.rs`, `reset_path.rs`, `validity.rs`, `main.rs`.
- No RAPI frame, settings record, API field or UI change. One description in `api/openapi.yaml`, one row in `docs/load-shedding.md`.
- After a restart, users see "paused by load shedding" instead of "Paused by the controller" with a **Resume** button.

## Safety impact

This decides when Nova may wake a controller by itself, so it touches authorization and RAPI. The rule that must hold: after a restart, Nova ends only a pause that it would have ended without the restart. Every doubt gives an external stop. The minimum off time and the resume dwell still apply. The off-time part only adds waiting. `safety-reviewer` reviews the design before implementation and the whole diff before archiving.
