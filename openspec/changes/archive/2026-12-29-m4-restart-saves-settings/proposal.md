# Proposal

## Why

On 2026-12-29, on the test charger, a current limit of 16 A set 12 s before a requested restart was lost: Nova came back at 14 A. A change of limits or of the schedule is stored 30 s after it is made, to spare the flash, and a restart does not wait for it. `m1-config` accepts this loss for a power cut. A restart that Nova makes itself can store the change first, as it does for the energy meter.

The same cause has three other effects:

- a lower limit is lost too: the higher one comes back;
- the schedule and the session limit are lost in the same way;
- while a setting waits for its delay, the meter and the session history are not saved before the restart either: up to 5 minutes of energy are lost.

## What Changes

- Before a restart that Nova makes (asked by a user, after an update, unattended), every unsaved user setting is stored at once, then the meter and the history as today.
- The wait keeps its limits (10 s, or 60 s after an update or unattended), and such a write starts under the rule of the meter: only while at least 5 s are left.
- Nothing changes in normal use: 30 s for limits and the schedule, one mode that charges per 10 s.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `firmware-runtime`: what a restart stores before it happens.
- `config`: the rate limit of a change of mode does not apply before a restart.

## Safety impact

- A lowered limit is no longer replaced by the higher one after a restart. Every cap still applies.
- An Off keeps its priority and its bounds. A settings write in its way starts with at least 5 s left, as a meter save does.
- Mode Normal set less than 10 s after the last write of a mode that charges is stored before the restart. Today the mode stored before it, for example Off, comes back.
- RAPI, authorization and the pause across a restart do not change.
- `safety-reviewer` checks the design and the code before the merge.

## Out of scope

- Power cuts, crashes and watchdog resets.
- The 30 s delay itself, and a manual pause or a Boost, which are not stored settings.
- The API, the stored records, the web UI and the guides.

## Impact

- `crates/config/src/manager.rs`, `crates/api/src/reset.rs`, `firmware/esp32/src/restart.rs`.
- About one more flash write per restart, only when a setting is unsaved.
