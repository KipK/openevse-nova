# Proposal

## Why

While a badge is required, an installer can allow a start without one from the web page or MQTT. The web page then offers **Start without badge**, and Nova already accepts `ON` on `charge_enabled`. The Home Assistant card cannot offer that button: nothing on MQTT says whether the installer allowed it, or whether the reader works. The card can only ask for a badge, or offer a button that Nova may refuse.

## What Changes

- Two state topics, `rfid` and `remote_start`, with the values of the HTTP state document, published only while a badge is required.
- Two Home Assistant entities on them, `rfid` and `remote_start`, announced under the same condition.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `mqtt`: the two topics.
- `home-assistant-discovery`: the two entities.

## Safety impact

- Read only: no command is added, and who may start a charge does not change. The rule of `rfid-access` still judges each `ON`.
- Both values are already public in `GET /api/v1/state`. No badge number or name is published.
- Anyone who reads the broker learns that a start without a badge is allowed, as anyone on the network does today.

## Out of scope

- A button of its own in Home Assistant: the switch `charge_enabled` does it.
- Changing the access settings over MQTT.
- The Lovelace card itself, in its own repository.

## Impact

- `crates/api/src/mqtt/publish.rs` and `discovery.rs`, `api/mqtt.md`.
- 16 B of static RAM (8 B per topic) and two more retained announcements.
