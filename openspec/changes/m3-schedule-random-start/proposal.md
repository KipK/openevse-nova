## Why

Many homes start their charge at the same minute, when the cheap hours begin. This makes a peak on the grid, and some countries ask chargers to spread the starts. The upstream firmware has a random start; Nova has none.

## What Changes

- An option of the schedule: "Random start", 0 (off, the default) to 60 minutes.
- Each start of a slot is delayed by a time within this window, different from one charger to the next. The start is **never before** the planned time: upstream can start earlier, outside the cheap hours.
- The state, MQTT and the web UI give the real start time.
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
- `config`: one optional entry of the user record, and the rule that allows it.
- `local-api`: one member of the schedule; `in_slot` is false during the delay.
- `mqtt`: what the topics of the schedule say during the delay.
- `web-ui`: the option.

## Safety impact

The delay can only keep the charge paused longer, through the gate that already waits for the schedule. No new gate, no change to a limit, no RAPI command added. The gate is a permission, so `safety-reviewer` reads the diff of the pure function and of the charger.

## Impact

`evse-core` (`schedule.rs`, pure functions, and `charger/decision.rs`), `config` (one optional entry), `api`, one line of firmware for the seed, `web-ui`, guides. No flash write at a slot start. The UI stays under its present size limit.

Starts from the specs as they are once `m3-cable-current-detection`, `m3-settings-by-subject` and `m3-controller-installer-tools` are archived.
