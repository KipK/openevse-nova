# Proposal: m3-mqtt-discovery

## Why

Nova publishes five values over MQTT and accepts no action. Home Assistant (HA) users must build every entity by hand, and a dashboard card has nothing to drive (plan M3 item 2). (owner) marks owner decisions of 2026-12-25.

## What Changes

- **Complete state (owner):** the charge, its measurements, limits, mode, Boost, session limit, and solar, schedule and load shedding when they are on. Each value has its own topic with a raw payload. A value that becomes unknown is published as `None`; until now the last number stayed.
- **Commands (owner):** mode, current limit, temporary limit, pause and resume (one switch), Boost and session limit, with the rules of the web page. Off by default, behind "Accept commands". Retained commands are ignored. A refusal is published with its reason. A broker that refuses the command topic does not cut the measurements.
- **HA discovery:** with "Home Assistant" on, Nova announces one device with all its entities and actions. Off by default.
- **Everything a dashboard card needs (owner):** the user chooses only the device, and the card finds each entity by a fixed identifier. The list is a documented contract.
- **Entity names in English only (owner):** the card translates.
- **UI and docs:** two checkboxes in the MQTT section; a guide in English and French.

## Out of scope

- The card itself: a new one, made for Nova, in its own repository.
- Vehicle data and limits in state of charge or range (`m3-vehicle-data`, next). Their identifiers are reserved here.
- Editing the weekly slots, installer settings or firmware over MQTT.
- Going back by hand to an older firmware (owner): nothing is published yet.
- The "Nova HA" integration, TLS, a discovery prefix other than `homeassistant`.

## Safety impact

MQTT messages can act on the charger for the first time. They take the same command path as the web page: no cap, gate or minimum off time is bypassed, and no installer setting is reachable. Risks: an old command replayed after a reconnect, an outsider with access to the broker, a flood or a refusal that cuts measurements. Mitigations: opt-in, retained commands dropped, a bounded command rate, measurement topics subscribed first and kept. `safety-reviewer` gates design and diff.

## Capabilities

### New Capabilities
- `mqtt-control`: commands received over MQTT, their format, limits and refusals.
- `home-assistant-discovery`: the announced device, its entities and identifiers, their updates and removal.

### Modified Capabilities
- `mqtt`: the published state; measurement messages alone never act.
- `config`: the two options in the MQTT record, no longer kept readable by the previous image; base topics `homeassistant` and `…/set` refused.
- `local-api`: the two options and `commands_refused` in the installer MQTT resource.
- `web-ui`: the same in the MQTT section.

## Impact

Crates `api`, `config`; `firmware/esp32` (MQTT task, one more command slot); `web-ui`; `tools/nova-nvs`; `tests/l2`; `api/openapi.yaml`, new `api/mqtt.md`; `docs/`. No new dependency. No API version change.
