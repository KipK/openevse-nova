## Why

Many homes start their charge at the same minute, when the cheap hours begin. This makes a peak on the grid, and some countries ask chargers to spread the starts. The upstream firmware has a random start; Nova has none.

## What Changes

- An option of the schedule: "Random start", 0 (off, the default) to 60 minutes.
- Each start of a slot is delayed by a random time within this window. The start is **never before** the planned time: upstream can start earlier, outside the cheap hours.
- The state and the web UI give the real start time.
- The end of the slot does not move.

## Out of scope

- Delaying a Boost, a resume by the user, or a start decided by the sun.
- A random delay after a power cut.
- Signals from the grid.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `charge-schedule`: a slot can start later than planned.
- `local-api`: one member of the schedule.
- `web-ui`: the option and the start time shown.

## Safety impact

The delay can only keep the charge paused longer, through the gate that already waits for the schedule. No new gate, no change to a limit, no RAPI command added.

## Impact

`evse-core` (`schedule.rs`, pure functions), `config` (one optional entry), `api`, `web-ui`, guides. No flash write at a slot start.
