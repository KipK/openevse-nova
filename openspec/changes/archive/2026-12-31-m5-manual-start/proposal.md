## Why

In mode Normal a car charges as soon as it is plugged in. Some owners want to start each charge themselves, without a badge reader.

Owner's decisions (2026-12-30): an option, off by default; after a power cut or a restart, a started charge goes on by itself and a car never started does not.

## What Changes

- New option "Start each charge by hand", on the Vehicle page, off by default. Off, nothing changes.
- With it on, in mode Normal, a plugged-in car waits for a start: **Start** on the page, a Resume over HTTP, `ON` on `charge_enabled` over MQTT (Home Assistant), or a short press on the front button that Nova owns.
- The start holds until the car is unplugged, through pauses, load shedding, a reached limit, mode changes, link cuts, restarts and power cuts. It is stored in flash at once.
- A start given during load shedding is kept: the charge begins when there is room.
- Solar, Scheduled and Boost work as before. Where a badge is required, the badge rules alone apply.
- Turning the option on, or badges off, does not stop an authorised charge.
- The API, MQTT and the charger's screen name the wait (gate `manual_start`). With the option on, `vehicle_connected` is null under the controller's boot lock.
- Some texts of the page are cut to stay in its size budget.

## Out of scope

- The badge access. Its permission is still forgotten at a power cut or a restart, unlike this start.
- Access control: anyone who can press Resume today can press Start.
- A start asked before the car is plugged in.
- The Lovelace card: it needs its own small change to show Start.

## Capabilities

### New Capabilities

`manual-start`: when a car waits, what starts it, how long the start holds, how it survives a restart.

### Modified Capabilities

`charge-constraints`, `charge-control`, `config`, `controller-display`, `firmware-update`, `load-shedding`, `local-api`, `mqtt`, `vehicle-wake`, `web-ui`.

## Safety impact

Touches what starts a charge. The new gate only adds a reason not to charge: it is AND-ed, changes no cap and opens no other gate. New risk: a stored start that outlives its car. It ends once the car is known absent, also at boot, and after 60 s if no car is seen; a car exchanged while Nova cannot see it is taken for the same one.

After a supply dip that restarts only Nova, a started charge resumes by itself; an earlier user pause is lost, as in a full power cut.

A controller without a working boot lock can still charge for a few seconds at power-up, before Nova pauses it.

Reviews: `architect` and `safety-reviewer` before implementation; `senior-dev` and `safety-reviewer` on the code.

## Impact

`evse-core` (gate, charger, screen), `config` (two entries, user writer), `api`, `firmware/esp32` (hand-over between the cores), `web-ui`, guides, L2 tests. No new route, record or task. No budget is raised.
