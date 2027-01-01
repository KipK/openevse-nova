# Proposal

## Why

Load shedding acts on power readings, and some arrive 10 s or more after the change. Many meters and home automations can say at once that the subscribed power is exceeded: on the owner's installation, that flag came 12 s before the reading once and with it four times.

## What Changes

- Load shedding takes one more optional input, an on/off "limit exceeded" signal, over MQTT or HTTP, from any source and in any country.
- The signal can only lower the current. It never replaces a power reading. Its absence, silence or error triggers nothing.
- While it is on, a reading over the limit lowers the current by the exact amount, as today. Without one after a delay (15 s, adjustable from 10 to 60 s), charging drops to 6 A. If the signal is still on after the same delay again, charging stays at 6 A while the meter is live and shows no overrun, else it pauses.
- Nothing rises while it is on. Afterwards the usual rules apply; a paused charge first waits for the rise filter time.
- A stuck signal is bounded: an "on" that is not repeated counts for 15 minutes at most, and a retained one is never used.
- The Measurements page sets the source and the delay. The Load shedding section says when the signal holds the charge.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `load-shedding`: the two steps of the signal, no rise while it is on, and what follows it.
- `grid-measurement`: when the signal counts as on.
- `mqtt`: the on/off payload, retained messages on this topic, a refused subscription.
- `http-inputs`: the member `grid_overrun`.
- `config`: storage of the source and the delay.
- `local-api`: the new settings and reading, and the reason `overrun_signal`.
- `web-ui`: the row, the delay and the status text.

## Impact

Crates `evse-core`, `config` and `api`, the ESP32 glue, the web UI, `api/openapi.yaml`, `api/mqtt.md`, and the guides in both languages. A new version of the MQTT record is written only when the signal is used. Existing UI texts are shortened to make room (design D9). To implement after `m5-round-figures` and `m5-manual-start`.

## Safety impact

On the path of the charging current, so `safety-reviewer` checks the design and the code. The signal acts through the existing shedding cap, combined by minimum with every other cap. It sends no command, writes nothing to flash and is lost at a restart. A false "on" slows a charge to 6 A, or pauses it without live readings. A false or missing "off" removes only this extra protection: the readings and their fallbacks still act.

## Out of scope

- Regulating on the signal alone, without a power limit and its readings.
- Reading a meter's own frame, or a wired contact.
- A signal per phase.
- A new MQTT topic or Home Assistant entity.
