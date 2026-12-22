# Proposal: m2-pause-across-restart

## Why

**A Nova restart during a pause of Nova's own strands the charge.** A fresh Nova that finds the controller asleep latches an external stop, and only a user ends it. Only an update leaves a hand-over note that avoids this. Load shedding makes gate pauses common, so a crash at night leaves the car uncharged. Seen on the owner's charger (L3, `m2-load-shedding` R10): after an installer restart during a shedding stop, with 16 A of room again, the unit stayed `paused` by `external` until a Resume.

**The minimum off time can be up to 5 s short** (L1, 25.0 s instead of 30 s). A pause right after a wake can miss the relay closure.

## What Changes

- The control core keeps the hand-over note up to date while a confirmed gate pause lasts. It clears it as soon as the pause is no longer only Nova's. Panics, watchdog resets and all planned restarts are then covered.
- Only the control core can set the note. The network core can only clear it.
- The note names the `otadata` entry that the next boot will come from. A unit flashed over USB, whose `otadata` is blank, has a value of its own.
- A boot accepts the note only after a software reset or Nova's own watchdog reset.
- The off time also starts at a pause sent after a wake whose only reading so far is 0x00.

## Out of scope

- A user pause, mode Off or an external stop across a restart: unchanged. The first and the last stay external stops.
- Power cuts, brownouts and the reset button: no note, as today.
- A new image that crashes and is rolled back: external stop, as today.
- Keeping load shedding readings or caps across a restart.
- Any flash write.

## Capabilities

### New Capabilities
None.

### Modified Capabilities
- `charge-control`: whose pause a sleeping controller is at Nova's start; when the off time starts.
- `firmware-update`: the hand-over note's rules (when it is set and cleared, what it names, which boots accept it).

## Impact

- `crates/evse-core` (`run_state.rs`, `charger/mod.rs`), `crates/api` (`handover.rs`, `queue.rs`).
- `firmware/esp32`: `handover_note.rs`, `control.rs`, `restart.rs`, `ota.rs`, `command_path.rs`, `reset_path.rs`, `validity.rs`, `main.rs`.
- No RAPI frame, settings record, API field or UI change. One description in `api/openapi.yaml`, one row in `docs/load-shedding.md`.
- Users see "paused by load shedding, resumes by itself" after a restart, instead of "Paused by the controller" with a **Resume** button.

## Safety impact

This decides when Nova may wake a controller by itself, so it touches authorization and RAPI. The rule that must hold: after a restart, Nova ends only a pause that it would have ended without the restart. Every doubt gives an external stop. The minimum off time (30 s from Nova's start) and the resume dwell still apply, and every gate must be open. The off-time part only adds waiting. `safety-reviewer` reviews the design before implementation and the whole diff before archiving.
