# Proposal

## Why

People think about a charge in battery percent or in distance, not in kWh. Nova cannot read the car itself, but many homes already have its values in Home Assistant or in a tool such as TeslaMate. Nova should read them, show them, and stop a charge on them.

## What Changes

- The installer can give Nova up to four MQTT topics, one raw number each: state of charge, range, remaining charge time in seconds, and the car's own charge limit. All are optional and independent. Range is in km or in miles, as chosen with the topics.
- A session limit can also be a state of charge or a range. It is offered only while Nova has that value.
- If the value stops arriving during a charge, the charge goes on.
- The values and the new limits appear on the web page, in the HTTP API, over MQTT and in Home Assistant, each only when it has a source. Two new MQTT commands set the new limits, when commands are accepted.
- The size gate of the `release` image goes from 1,372,864 B to 1,422,864 B: the space kept for TLS goes from 200,000 B to 150,000 B (owner decision).

Out of scope: any manufacturer API, JSON payloads, unit conversion, several cars, recognising the car, a price or a departure time worked out from these values, the Lovelace card, a history.

## Capabilities

### New Capabilities
- `vehicle-data`: the values of the car, where they come from, when they are available and how they are shown to clients.

### Modified Capabilities
- `session-limits`: limits by state of charge and by range.
- `config`: the record of the vehicle topics, the new limits in the user record, the factory reset order.
- `local-api`: the vehicle settings, the vehicle values in the state, the session limit command.
- `mqtt`: the published vehicle topics.
- `mqtt-control`: two commands.
- `home-assistant-discovery`: six entities.
- `web-ui`: the Vehicle section, the limit window, the Charge screen.
- `firmware-runtime`: the size gate.

## Safety impact

The new limits can only pause a charge. They use the existing gate `session_limit`: no new gate, no cap, no RAPI frame, no change of the resume rules. A wrong, late or hostile value can stop a charge early, or not stop it; it can never start one, raise a current or open another gate. Electrical safety stays with the controller, and the battery's with the car. `safety-reviewer` checks the design, then groups 1 and 2.

## Impact

- Starts from `main` with `m3-mqtt-discovery` and `evolve-nvs-config` merged.
- Crates `evse-core`, `config`, `nvs-map`, `api`; `firmware/esp32`; `web-ui`; `tools/nova-nvs`; `api/openapi.yaml`, `api/mqtt.md`; guides and help in English and French.
- Nothing is published yet: `api_version` does not change, and no older firmware is supported by hand.
