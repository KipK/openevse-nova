# Design

## Context

See `proposal.md` for the why. What exists: one MQTT task on core 0 (`firmware/esp32/src/mqtt.rs`) with one boxed session, a pure policy in `crates/api/src/mqtt/`, a scheduler that publishes five values, and a structural test that forbids any path from MQTT to the charger. HTTP commands go through `api::queue::Slots` and `command_path::submit`.

The dashboard card is a separate, later project. This change fixes the contract it needs.

### Facts and assumptions

| # | Fact | Evidence |
|---|---|---|
| A1 | `release esp32` is 1,334,928 B, 37,936 B under its gate of 1,372,864 B | CI run 51826456111, 2026-12-25 |
| A2 | A QoS 0 publish must fit whole, topic included, in the 1,024 B transmit arena of `minimq` | `m2-mqtt-client` A19; `mqtt.rs` `MQTT_TX` |
| A3 | `minimq` 0.13.6 accepts a closure `FnOnce(&mut [u8]) -> Result<usize, E>` as a payload, so a message can be written straight into the arena | `minimq-0.13.6/src/publication.rs:95` |
| A4 | A session holds 6,056 B of heap (3,584 B of buffers, 2,472 B of future); outside a session, none | `m2-mqtt-client` design, task 6.5 [L2], measured 2026-12-20, not since |
| A5 | On esp32 every static byte costs a heap byte; the scheduler is a static of the task future | `m2-mqtt-client` A3 |
| A6 | `command_path::submit` waits at most 1,000 ms plus 50 ms; dropping its future frees the slot, and a copy still queued is refused | `command_path.rs`, `queue.rs` |
| A7 | `SLOTS` is 4, one per HTTP connection; a fifth user could make HTTP answer 503 | `queue.rs:48` |
| A8 | The broker sets the retain flag only on a message sent because of a new subscription | MQTT 3.1.1 §3.3.1.3; MQTT 5 with Retain As Published = 0 |
| A9 | A session starts clean, so commands sent while Nova is away are not delivered later | `m2-mqtt-client` D3 |
| A10 | Home Assistant ignores unknown keys in a discovery payload | `extra=REMOVE_EXTRA` in `homeassistant/components/mqtt/{sensor,number,select,binary_sensor,button,event}.py`, read 2026-12-25 |
| A11 | `None` sets a sensor, a binary sensor, a number and a select to unknown | same files: `PAYLOAD_NONE`, `payload_reset`; `select.py` `_message_received`: a payload equal to `none`, any case, clears the option |
| A12 | An empty retained payload on a discovery topic removes the entity | Home Assistant MQTT documentation |
| A13 | The start message of Home Assistant is `online` on `homeassistant/status`, not retained by default | `mqtt/const.py` `DEFAULT_BIRTH` |
| A14 | A card can read the unique ids of a device's entities without an administrator account: `config/entity_registry/get_entries` has no `require_admin` | `components/config/entity_registry.py:153`, read 2026-12-25 |
| A15 | The MQTT record is at most 560 B; v3 is written without a solar topic, v4 with one | `config/src/record.rs:34`, `newest_version` |
| A16 | A base topic is at most 32 B, a host name at most 32 B | `record.rs`, `openapi.yaml` `Info` |
| A17 | A SUBSCRIBE refused by the broker's access rules ends the session | `mqtt.rs` `kind_of` |
| A18 | Flash cost of this change | **unverified**, probe 0.1 |

## Goals / Non-Goals

**Goals:** one table in code as the single source of topics, entities and documentation; no path from MQTT to the charger other than `command_path`; no more heap per session than the future needs; the shortest gap in meter values after a reconnection.

**Non-Goals:** a general discovery library; a configurable prefix; a queue of commands.

## Decisions

### D1. One discovery message per entity, not one per device
The plan foresaw a single device message. It holds every entity, several kilobytes, and would have to fit whole in the transmit arena (A2), taken from the heap of every session. One message per entity stays under 1,024 B with the arena of today. Home Assistant groups them by the device identifier.
*Rejected:* the device message (heap); streaming a payload larger than the arena (`minimq` has no such call).

### D2. Two tables, no JSON state
`api::mqtt::publish` keeps one raw topic per value; the entities point to these topics. A template converts units (mA to A, Wh to kWh, ddegC to °C), since topics keep integers with a unit suffix.
*Rejected:* one JSON state topic: it does not fit the arena, and every client would parse all of it at each change.

- Topic table: name, kind (plain, remaining time, charging time), condition (always, solar, shedding, schedule, solar or shedding).
- Entity table: key, English name, topic, component without and with commands, device class, unit and template, condition.

`Last` shrinks from 32 B to 8 B (32-bit digest, time in s), so 44 topics take 352 B against 160 B today (A5). A digest collision only delays a value to its next refresh, at most 60 s.

### D3. Contract for the card
Written in `api/mqtt.md`, beside `openapi.yaml`. An L1 test compares it with the tables: a key, topic or unit that differs fails the build.

The card's lookup: device, then its registry entries (A14), then the unique id without its `nova_<mac>_` prefix, then the key. It never parses a name or an entity id, which the user can change.

A setting keeps one key whether it can be written or not: `current_limit` is a number with commands on, a sensor otherwise. The component not in use is removed in the same pass.

Reserved for `m3-vehicle-data`: `vehicle_soc`, `vehicle_range`, `vehicle_charge_time_left`, `vehicle_charge_limit`, `session_limit_soc`, `session_limit_range`. The four vehicle values are optional and independent (owner): some cars publish only the state of charge. An entity will exist only for a value that has a source, and a limit only with its value.

### D4. Commands
- One subscription, `<base>/set/+`, only with the option on. Measurement topics are never under the base topic (existing validation), so the two never mix.
- `api::mqtt::command`: pure; topic suffix and payload in, `evse_core::charger::Command` or a refusal out. It copies nothing from the receive buffer.
- `mqtt.rs` awaits `command_path::submit` in the session loop. Order is kept with no queue. The wait is a few ms, and 1,050 ms at worst when core 1 is stalled (A6); measurement messages wait in TCP meanwhile.
- At most 4 commands per 1,000 ms, else refused as busy without waiting: a flood then costs a parse per message and never a wait.
- `SLOTS` goes from 4 to 5 (A7).
- `0` on a session limit topic reads the kind in force from the snapshot. A change between the read and the command can at worst remove a limit set in the same instant.
- Refusals: `command_refused`, a JSON object, because the event entity of Home Assistant needs one. It is an output only; inputs stay raw values.

*Rejected:* a queue drained by a second task (static RAM, order across tasks, one more owner of the commands). Commands at QoS 1: a duplicate would restart the count of a session limit.

### D5. When announcements are published
A pass writes every row of the entity table, either its message or an empty one, one row per loop turn, between two `poll()`. Started by: the end of the connection steps, a live `online` on `homeassistant/status`, a change of the inputs of the table (options, commands, installer maximum). At most one pass per 10 s; a request in between waits.

The state scheduler is reset at the end of the pass and once more 10 s later: Home Assistant subscribes to a value only after it has processed the entity, and the values are not retained.

Subscriptions in order: measurements, `set/+`, `homeassistant/status`. So the meter values come back first after a cut.

Announcements are retained: the entities survive a restart of Home Assistant while the charger is off. The price is what remains on the broker when Nova never comes back (R3).

### D6. Removal
Turning the option off sets a flag in RAM; the next session runs one pass of empty messages and clears it when the pass is complete. A power cut in between leaves the announcements; turning the option on and off again removes them. No flash write for that.

### D7. Record
Version 5 of the MQTT record: v4 plus two booleans, always written. `newest_version` and its tests go away: an MQTT record was written in an older version only so that the previous image could read it, and the owner does not want that kept up (2026-12-25: no firmware is published). Versions 1 to 4 are still read.

The automatic rollback of a new image that fails its first 30 s is not affected: every MQTT store is refused before the image mark, so the image it returns to finds the record it wrote.

The two bytes count in `mqtt_record_len`: everything at its longest is 98 B too long instead of 96.

### D8. Budgets
| Resource | Bound |
|---|---|
| Flash, `release esp32` | +20,000 B at most for the whole change, UI included. Above it: stop and ask the owner |
| Static RAM, esp32 | +400 B |
| Session heap | +512 B, in the future only |
| Largest announcement, 32 B base topic and host name | 900 B, asserted at L1 for every row |
| UI | the budget of `web-ui`, reported with `tools/ui-size.sh` |

### D9. What the owner's Home Assistant sees
Nothing until the option is turned on. No local Home Assistant is set up (owner, 2026-12-25): the checks against a real one are made on the owner's, in group 7, and turning the option on there is theirs to decide. Before that, the announcements are checked at L1 (fields, sizes) and at L2 (a test client on the broker of the suite), and the facts about Home Assistant come from its source and documentation.

### D10. Owner's agreement
2026-12-25: the owner agrees to the proposal and to the list of entities. Schedule slots are shown, not edited, over MQTT.

## Failure modes

| Step | Event | Behaviour |
|---|---|---|
| Command received | session lost before the answer | the future is dropped: not yet run, it is never applied; already run, it stays applied and the state shows it |
| Command received | core 1 stalled | refused after 1,050 ms (`Slots::run` refuses it later) |
| Command received | factory reset holds the latch | refused as busy |
| Command received | settings stored in the same turn | the session closes before the next message is handled |
| Broker replays an old command | reconnection | dropped: retain flag set (A8), clean session (A9) |
| Command delayed in the network | up to 45 s, the bound of a dead session | applied late. Same class as a slow HTTP client; the state shows it. Accepted |
| Pass under way | cut, or upload | the next session starts a full pass; every row is idempotent |
| Pass under way | option changes | the inputs differ at the end: another pass |
| Home Assistant restarts in a loop | many `online` | one pass per 10 s at most |
| Access rules refuse `set/+` or `homeassistant/status` | A17 | the session ends as `refused`, meter values included: load shedding falls back. Visible at once in the MQTT section; the guide lists the topics to allow |
| Solar, schedule or shedding turned off | rows no longer apply | removed at the next pass |
| Controller link down | values stale | `None`, `status` `unknown` |

## Invariants (property tests)

- INV1: no message on a measurement topic, `homeassistant/status` or an unknown topic yields a command.
- INV2: no retained message yields a command.
- INV3: over any second, at most 4 commands reach `submit`.
- INV4: for any inputs, each key is announced by at most one component, and every other component of it is emptied in the same pass.
- INV5: every announcement is valid JSON within the bound of D8, whatever the host name and base topic allowed by validation.

## Risks / Trade-offs

- [R1] Anyone who can publish on the broker controls the charge, without TLS until M6 → off by default, said beside the checkbox, installer settings out of reach.
- [R2] Flash: after this change about 18 KB may remain for `m3-vehicle-data` and M4 → probe first (0.1), budget D8. The planned way out stays the UI in the file system partition.
- [R3] Announcements remain when MQTT is turned off, the broker or the unit is replaced, or after a factory reset → the UI warns; deleting the device in Home Assistant clears them.
- [R4] `current_ma` and the others now publish `None` instead of nothing. A client that reads them as numbers must accept it → no released version yet; stated in `api/mqtt.md`.
- [R5] More values recorded by Home Assistant → 5 s and 60 s limits, unchanged values sent once a minute.
- [R6] `default_entity_id` is recent; an older Home Assistant builds the entity id from the names → no effect on the card (D3).

## Migration Plan

An update changes nothing visible: both options are off, the five topics keep their names, and the stored MQTT settings are read as they are. Going back by hand to an older image is not supported.
