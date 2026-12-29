# Proposal

## Why

Nova accepts charging commands over HTTP but needs a broker to receive meter and vehicle data. A local automation should be able to supply these values directly, including on a unit with MQTT disabled.

## What Changes

- Accept partial JSON reports at `POST /api/v1/inputs/measurements` and `POST /api/v1/inputs/vehicle`. A field can supply a value, explicitly report unavailability with `null`, or be omitted to leave that input alone.
- Choose one source per quantity in Measurements and Vehicle. Keep existing MQTT setups on upgrade. Allow mixed installations without automatic failover.
- Issue, replace and revoke one persistent, write-only integration token from Access. Store only a verifier. Keep readings in RAM.
- Use the existing state, WebSocket, MQTT and Home Assistant outputs for either source.

## Capabilities

### New Capabilities

- `http-inputs` — report formats, atomic acceptance, ordering, diagnostics and error semantics.

### Modified Capabilities

- `api-auth` — token scope, installer control and revocation.
- `config` — versioned source choices, verifier storage, reset and recovery.
- `local-api` — installer source settings, token management and vehicle state.
- `grid-measurement` — trusted construction of readings through one shared interface.
- `load-shedding` — availability per required input and operation without MQTT.
- `solar-divert` — the same per-input filters for either transport.
- `vehicle-data` — four independently sourced car values.
- `mqtt` — exclusive subscriptions and source-independent publications.
- `home-assistant-discovery` — announce vehicle entities for either source.
- `web-ui` — configure sources, diagnose reports and manage the secret.

## Safety impact

False readings can defeat load shedding or cause an early or missed session stop. The sender must be trusted. Nova timestamps accepted reports locally, applies existing validity, recovery and fallback rules and keeps the existing current caps and permission gates. An input token grants no installer privileges. Plain HTTP exposes the token and data to anyone able to observe the connection. Use only a trusted isolated network.

## Out of scope

A Home Assistant integration, command changes, selective clearing of session limits, manufacturer APIs, TLS, a history of reports, automatic retries, broker bridges and redundant feeds for one quantity.

## Impact

`api`, `config`, `nvs-map`, `evse-core`, ESP32 firmware, `nova-nvs`, web UI, API contracts, guides and tests. Existing MQTT-only clients keep their topic names, command rules and payloads.
