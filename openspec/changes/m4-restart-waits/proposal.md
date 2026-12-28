# Proposal

## Why

A restart that a user asks for waits for the pending writes, but for 2,000 ms at most, then restarts anyway. A slow store (3,287 ms measured on a board, bound 5,000 ms) can take longer, so a mode Off, a setting, the last meter save or a session can be lost although nothing failed. The owner asked on 2026-12-28 that a restart always wait for the writes it needs.

## What Changes

- The limit of a requested restart goes from 2,000 ms to 10,000 ms. The restart still happens as soon as everything is stored, so a normal one is no slower.
- The meter save and the sessions waiting to be stored follow one rule: a write starts before a restart only while at least 5,000 ms of the limit are left, the time within which an Off commanded during it is stored. Today the figure is 1,400 ms.
- The meter is also saved before a restart when the last store was slow. Today that save is skipped, and up to 5 minutes of energy are lost.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `firmware-runtime`: the limit of a requested restart.
- `energy-meter`: the save before a restart no longer depends on the speed of the last store.
- `session-history` (added by `m4-session-history`): the time left for a write before a restart.

## Safety impact

- Charging current, RAPI and authorization do not change. During the wait Nova keeps controlling the charge and answers commands, as in the 60 s wait after an update.
- A stored Off is safer: with slow storage it can take up to 5,000 ms, which the present limit cuts.
- A charger whose storage fails still restarts, after 10 s instead of 2 s.
- Reviews by `architect` and `safety-reviewer` come before any code.

## Out of scope

- A wait without a limit: a failed storage would then prevent every restart.
- Power cuts, crashes and watchdog resets, which nothing can delay.
- The 60 s limit of a restart that nobody asked for and of one after an update.
- A message in the web UI during the wait.

## Impact

- `crates/api/src/reset.rs` (limits and the meter rule), `firmware/esp32/src/restart.rs` and `config_task.rs` (the duration of the last store is no longer needed).
- Four L2 test files whose delays were chosen around 2,000 ms.
- No change of the API, the stored records, the web UI or the guides.
- Archived after `m4-session-history`, which adds the `session-history` capability.
