## Why

When Nova restarts during a pause of its own (load shedding, sun, schedule), it takes that pause back and resumes the charge by itself. It does so only if it owns the front button, because a press could otherwise have stopped the charge unseen. The Wi-Fi builds of controller firmware 9.x have no working front button, and the chargers sold today have none at all (owner, 2026-12-26), so Nova can never own it. On these controllers, any restart of Nova during such a pause, an update included, leaves the charge in "paused externally" until someone presses Resume. At night, the car is not charged.

The same condition keeps the controller's boot lock closed during a wait after a power cut, and hides that the car left.

## What Changes

- A controller version that starts with "D" (`D9.0.0.legacy`, a development build) is understood as generation 9. Today Nova shows the text correctly but treats the version as unknown.
- Nova recognises a controller **without a working front button**: it refuses the button command itself, not only its effect.
- On such a controller, the two rules above apply as when Nova owns the button.
- A user pause is no longer ended by a controller that wakes by itself there: nobody can have pressed.
- The warning "button not under Nova control" is not given for a button that does not exist.
- A controller that has a button but does not hand it over keeps today's caution.

## Out of scope

- Any new button feature, in Nova or in the controller firmware (owner, 2026-12-26).
- A pause by the user, mode Off or an external stop across a restart: unchanged, a Resume is needed.
- Power cuts and controller restarts: unchanged.
- The hand-over note, its place and its checks: unchanged.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `charge-control`: what a controller without a button is, and the rules that required an owned button.
- `rapi-protocol`: versions with a "D" prefix.
- `firmware-update`: the note after an update on a controller without a button.
- `rapi-link`: a refused feature write is told apart from a refused reading.

## Safety impact

This lets Nova resume a charge by itself in a case where it did not. The risk is to undo a stop made by a person. It is excluded by the source of the controller: the command that Nova sends and the code that reads the button are compiled together or not at all. Everything else that guards the hand-over stays. When in doubt (no answer, old or unknown version, flag that does not follow), the button counts as present. `safety-reviewer` pass before implementation and before archiving.

## Impact

`evse-core` (one predicate, four uses), `rapi` (one outcome), the controller model of the tests, `tools/nova-rapi-relay`. No change to the API, the stored settings or the web UI.
