# Proposal: m2-mqtt-client

## Why

M2 load shedding needs grid measurements. The owner's meter is a LiXee ZLinky on a Linky in standard mode, paired with zigbee2mqtt. Its values reach the house's MQTT broker, either from zigbee2mqtt or republished by Home Assistant. On 2026-12-19 the owner moved MQTT ahead of the measurement input and shedding (plan M2 items 1–2, M3 item 2). This change is the transport only:
- Nova connects to the broker;
- it receives one raw number per measurement topic;
- it hands each number onward through a small volatile interface;
- it publishes a minimal state.

The next change, `m2-meter-input`, gives those numbers meaning: validity, freshness per source, and one adapter shared with the API input.

## What Changes

- **Settings.** A new `mqtt` configuration record, installer-only, holds:
  - enabled, broker host and port, client id and user;
  - the password, stored as a secret and never echoed;
  - the base topic;
  - one topic for each of 5 measurement quantities: grid power, grid current on L1, L2 and L3, and grid voltage.

  The record is stored only when the installer saves it. It applies without a restart, once stored.
- **Connection.**
  - One TCP connection to the broker. It waits for the station network, then reconnects with a bounded backoff.
  - Last will and availability on `<base>/availability`.
  - The session buffers are taken from the heap only while connected, with a heap floor. A connection the heap cannot afford is not attempted; it is retried later, never a reset.
- **Measurement topics.**
  - The payload is a raw number. No JSON is parsed.
  - A total parser gives thousandths of the unit, or an error code.
  - Values the broker replays from its retained store are dropped.
  - Each quantity has a latest-value cell in RAM: the value or the error, and the receive time. A settings change clears every cell.
  - Nothing received is ever written to flash.
- **Publication.** Raw values on `<base>/status`, `current_ma`, `power_w`, `session_wh` and `total_wh`, QoS 0. Each topic is published on change, at most once per 5 s, and again every 60 s. Only availability and status are retained.
- **API.** `GET`/`PUT /api/v1/installer/mqtt`:
  - the settings, with the password reported as `password_set`;
  - a status block: connection state, last error, and per quantity the latest value or error with its age.
- **Web UI.** The MQTT section replaces its placeholder with the installer form and the connection status.
- **Storage.** A seventh record kind, `Mqtt`, with a new key code. The map's two-of-four-bit codes are exhausted (`nvs-map`), so they are extended to two-of-eight-bit codes. The factory reset erases the record.
- **Probes first.** The client library and the memory and flash budget are decided by probe 0.1, which measures them:
  - Candidates: `rust-mqtt` 0.6.0 (recommended), `minimq` 0.13.6, `mqttrust` 1.0.0, or a minimal in-house client.
  - The decision rule is in design D2. It can make `m2-ap-heap-on-demand` a prerequisite.

## Out of scope

- Home Assistant MQTT discovery, MQTT commands, and the Nova HA integration (M3).
- Topic names and payloads frozen as a public contract (M3). The topics here may change before release.
- TLS (MQTTS, M6). Not blocked: the transport is generic over an async byte stream, a TLS flag fits a later record version, and its CA belongs in the FS partition. Memory budget: design D9.
- Meaning, validity, plausibility, freshness and expiry of measurements, and source selection between API and MQTT (`m2-meter-input`).
- Shedding and divert.
- Resolving `.local` broker names, unless owner question Q1 asks for it (probe 0.3).
- MQTT 3.1.1, unless the chosen library offers it at no cost (D2).

## Capabilities

### New Capabilities
- `mqtt`: broker connection and reconnection, availability and last will, measurement subscriptions with the raw payload parser and the volatile hand-off, state publication and its rate bound, memory admission, and no flash writes from MQTT traffic.

### Modified Capabilities
- `config`: the `mqtt` record, its validation, store-then-apply without a restart, its fail-safe when unreadable, and the factory reset order.
- `local-api`: the installer MQTT resource.
- `web-ui`: the MQTT section, which is no longer a placeholder.

## Impact

- Crates:
  - `evse-core`: measurement quantities, the payload parser and the reading type;
  - `config` and `nvs-map`: record, key code, validation, factory reset;
  - `api`: route, `openapi.yaml`, and the pure session policy (`api::mqtt`).
- Firmware: one more station socket, the MQTT task on core 0, and the readings cell in `shared.rs`.
- `tools/nova-nvs`: `--mqtt-*` provisioning, with the password on stdin.
- `web-ui`.
- L2 harness: a pinned Mosquitto container.
- One new firmware dependency, the client chosen by probe 0.1.
- Archive order: after `m2-phases-energy-meter`, whose `config` delta this change's factory-reset delta builds on.

## Safety impact

MQTT sends no RAPI, changes no cap, gate or current, and nothing received reaches the constraint resolver in this change. It still touches the safety path indirectly, so it is flagged for `safety-reviewer` (task 0.7):
- **Off persistence.** A seventh record kind adds work to a collecting store, so the Off bound behind one is measured again (task 6.9). A broker flood shares core 0 with the `config` task, so the core-0 work per received message is bounded and yields (D6, task 6.8).
- **Heap shared with core 1 and the radio.** The session never takes the heap below `HEAP_FLOOR_BYTES` (D5).
- **Future current limits.** The hand-off interface is the input of shedding. Its invariants are tested here: retained replays dropped, an error replaces the value, a settings change clears the cells, receive times are monotonic. Absent or stale data must make shedding fall back safe in `m2-meter-input`.
- **Factory reset.** The record holds a secret. It is erased before the credentials, so the claim order is unchanged.
