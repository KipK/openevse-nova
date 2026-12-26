## Why

When Nova pauses, the controller "sleeps": it stops offering current but the vehicle still sees a charger that is present. Some vehicles stay awake, report an error or do not start again after such a pause. For them, the upstream firmware can disable the charger instead, so that the vehicle sees it as out of service. Nova never does.

## What Changes

- An installer option, **off by default**: "Switch the charger off for the vehicle during a pause".
- Nova pauses as today, waits until the relay is open, then disables the controller (`$FD`). It never disables a controller that is delivering current: `$FD` opens the relay without letting the vehicle stop first.
- A resume wakes the controller as today (`$FE`).
- While the charger is off this way, the controller cannot tell whether a vehicle is there. Nova says "unknown" and keeps the session open until the next wake.
- A controller found disabled that Nova did not disable is left alone, as today.

## Out of scope

- Turning it on by itself for a vehicle.
- Waking a vehicle that sleeps by toggling the pilot.
- Any change while the option is off.

## Capabilities

### New Capabilities

- `disabled-pause`: the option, its order of commands, and what is known while the charger is off.

### Modified Capabilities

- `rapi-link`: `$FD` becomes possible, under strict conditions.
- `local-api`: the option.
- `web-ui`: the option and the state shown.

## Safety impact

This touches the pause and resume core, the most sensitive part of Nova.

- The pause itself does not change: `$FS` first, same delays. `$FD` only comes on a relay already read as open.
- New risk: a charger that stays off. If Nova loses track of its own `$FD`, nobody may be able to charge without a power cut. The option therefore lets a user resume a controller found disabled.
- Nova never sends `$FE` by itself to a controller that something else disabled.
- `architect` and `safety-reviewer` reviews before implementation, `safety-reviewer` before archiving, and a real vehicle before it is recommended to anyone.

## Impact

`rapi` (one command, reconciliation), `evse-core` (`run_state.rs`, sessions), `config`, `api`, `web-ui`, `tools/nova-rapi-relay`, guides.
