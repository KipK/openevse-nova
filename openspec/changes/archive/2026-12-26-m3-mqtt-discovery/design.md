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
| A4 | A session holds 6,456 B of heap (3,584 B of buffers, 2,872 B of future); outside a session, none | probe 0.1 [L2 esp32s3], baseline f4755264, 2026-12-25 |
| A5 | On esp32 every static byte costs a heap byte; the scheduler is a static of the task future | `m2-mqtt-client` A3 |
| A6 | `command_path::submit` waits at most 1,000 ms plus 50 ms; dropping its future frees the slot, and a copy still queued is refused | `command_path.rs`, `queue.rs` |
| A7 | `SLOTS` is 4, shared by 10 HTTP connection tasks (7 on the station, 3 on the access point): a client that finds none free gets 503. MQTT never holds more than one. A command that timed out keeps its place in the channel until core 1 takes it, so a control loop stalled for several seconds fills it whatever its size. The command channel has its own literal 4, and `KEPT_PUTS` copies `SLOTS` | `net.rs:37`, `:47`, `queue.rs:48`, `command_queue.rs:12`, `crates/api/src/installer.rs:95` |
| A8 | The broker sets the retain flag only on a message sent because of a new subscription. So a bridge that reconnects can forward an old retained command as a live one. With MQTT 5 and Retain As Published = 1, the flag of the publisher is kept; 3.1.1 has no such option | MQTT 3.1.1 §3.3.1.3; MQTT 5 §3.8.3.1; `minimq` `SubscriptionOptions::retain_as_published` |
| A9 | A session starts clean, so commands sent while Nova is away are not delivered later | `m2-mqtt-client` D3 |
| A10 | Home Assistant ignores unknown keys in a discovery payload | `extra=REMOVE_EXTRA` in `homeassistant/components/mqtt/{sensor,number,select,binary_sensor,button,event}.py`, read 2026-12-25 |
| A11 | `None` sets a sensor, a binary sensor, a number, a select and a switch (`switch.py`, read 2026-12-26) to unknown | same files: `PAYLOAD_NONE`, `payload_reset`; `select.py` `_message_received`: a payload equal to `none`, any case, clears the option |
| A12 | An empty retained payload on a discovery topic removes the entity. The registry key is (domain, platform, unique id), so a sensor replaced by a number is another entity: its name chosen by the user does not follow | Home Assistant MQTT documentation; `helpers/entity_registry.py` |
| A13 | The start message of Home Assistant is `online` on `homeassistant/status`, not retained by default | `mqtt/const.py` `DEFAULT_BIRTH` |
| A14 | A card can read the unique ids of a device's entities without an administrator account: `config/entity_registry/get_entries` has no `require_admin` and returns `unique_id` | `components/config/entity_registry.py:153`, `helpers/entity_registry.py` `extended_dict`, read 2026-12-25 |
| A15 | The MQTT record is at most 560 B; v3 is written without a solar topic, v4 with one | `config/src/record.rs:34`, `newest_version` |
| A16 | A base topic is at most 32 B, a host name at most 32 B | `record.rs`, `openapi.yaml` `Info` |
| A17 | A refused SUBSCRIBE ends the session today, then a wait of 60 s. This is Nova's choice: `minimq` returns `Peer(Rejected)` and leaves the connection up | `mqtt.rs:653`, `reconnect.rs:123`; `minimq` `session/inbound.rs:21-33`, `:235-246` |
| A18 | Flash of `release esp32`: +20,576 B measured for the MQTT part (topics, entities, pass, commands) written with the rules of D2; +34,128 B without them. A row of the entity table costs 60 B, the rest is fixed. The whole change, UI and settings included: 24,400 to 27,900 B, extrapolated, about 3,000 B either way | probe 0.1 [L1 size], branch `probe/mqtt-discovery-size` f8ad8129 |
| A19 | A `value_template` that fails leaves the old value and logs a warning; it runs before the test for `None` | `mqtt/models.py`, `mqtt/sensor.py`, read 2026-12-25 |
| A20 | A number outside `min` and `max` is logged as an error and ignored | `mqtt/number.py`, read 2026-12-25 |
| A21 | MQTT `text` accepts no `state_topic` (it then shows the last text sent) and has `pattern` | `mqtt/text.py`, read 2026-12-25 |
| A22 | `~` is replaced at the start or end of any string value whose key ends with `topic` | Home Assistant MQTT source, read 2026-12-25 |
| A23 | A QoS 0 publish waits until the broker has acknowledged its bytes: `flush` returns only when the send queue is empty | `minimq` `operations.rs` `send_qos0`; `embassy-net-0.9.1/src/tcp.rs:630`. Median 30 ms, p90 50 ms, max 320 ms over 282 publishes [L2, emulator, probe 0.1], not representative of Wi-Fi. Task 2.3, same emulator: median 22 to 31 ms, p90 42 ms, max 51 ms |
| A24 | `Connection::drive()` never reads the socket; only `poll()` does. `select` polls its first future first, and a dropped `poll()` loses nothing | `minimq` `session/drive.rs:59-104`, `:153-175`; `embassy-futures` `select.rs` |
| A25 | Validation accepts control characters in a base topic, 6 B each in JSON | `config/src/validate.rs:705` |
| A26 | The permanent limit is clamped to the installer maximum in the same call; a Boost, a session limit and its restored value stay within their command's upper bound | `charge-control` spec; `charger/types.rs:13-27`; `validate.rs:277` |

## Goals / Non-Goals

**Goals:** one table in code as the single source of topics, entities and documentation; no path from MQTT to the charger other than `command_path`; no more heap per session than the future needs; the shortest gap in meter values after a reconnection.

**Non-Goals:** a general discovery library; a configurable prefix; a queue of commands.

Values the web page shows and MQTT does not, on purpose:
- the grid current of L1 to L3: only the load shedding section shows it, it takes three rows, and it comes from the user's own broker;
- each current cap and the source of the voltage: only the details window shows them; `limited_by` and `permitted_current` say what decides;
- the kind of shedding fallback: `shedding_current` reads 0 A or 6 A;
- the age of a value: a value too old reads unknown.

## Decisions

### D1. One discovery message per entity, not one per device
The plan foresaw a single device message. It holds every entity, several kilobytes, and would have to fit whole in the transmit arena (A2), taken from the heap of every session. One message per entity stays under 1,024 B with the arena of today. Home Assistant groups them by the device identifier.
*Rejected:* the device message (heap); streaming a payload larger than the arena (`minimq` has no such call).

### D2. Two tables, no JSON state
`api::mqtt::publish` keeps one raw topic per value; the entities point to these topics. A template converts units (mA to A, Wh to kWh, ddegC to °C), since topics keep integers with a unit suffix.
*Rejected:* one JSON state topic: it does not fit the arena, and every client would parse all of it at each change.

- Topic table, 47 rows: name, kind (plain, remaining time, charging time), setting or not, condition (always, solar, shedding, schedule, solar or shedding).
- Entity table, 56 rows: the columns of D3. The template is one of a few conversions, an enum, never a string per row (flash).
- Every conversion passes `None` through, or the last number would stay on screen (A19): `{{ value if value == 'None' else value|int / 1000 }}`. Command templates round before `int`. Minutes are rounded up to a whole number, so a countdown never shows 57.3 min, and reads 0 only at its end.
- Size rules, worth 13,500 B in the probe: one payload type for every publish (`minimq` copies its whole publish path for each type), one writer behind `dyn Write` for rendering and digesting, no inlining of the functions that name codes (a `match` that returns a `&str` also costs static RAM).
- A message that does not fit in the arena is skipped and logged. Today the error ends the session, and one bad row would then repeat at each reconnection.
- `closed_gates`, `warnings` and `schedule_slots` are written straight into the arena, and digested as they are written; no 255 B buffer lives in the session future.

`Last` shrinks from 32 B to 8 B: a 32-bit digest and a wrapping time in ms, so 47 topics take 376 B against 160 B today (A5). For a remaining time, the expected end takes the place of the digest. A digest collision only delays a value to its next refresh, at most 60 s.

### D3. Contract for the card
The tables below are the reference of `api/mqtt.md`, beside `openapi.yaml`. An L1 test compares it with the tables in code: a key, topic, unit or range that differs fails the build.

The card's lookup: device, then its registry entries (A14), then the unique id without its `nova_<mac>_` prefix, then the key, whatever the domain. It never parses a name or an entity id, which the user can change.

A setting keeps one key and one unit whether it can be written or not: `current_limit` is a number with commands on, a sensor otherwise. The component not in use is removed in the same pass.

Counts: 48 topics. 50 entities show a value; with commands on, 6 of them can be written and 5 more act: 55 entities. A pass has 61 rows: 55, plus the 6 other components.

"÷" is the conversion of the topic. "s", "b" are sensor and binary sensor. "m" is state class `measurement`, "ti" `total_increasing`. All sensors that hold a code are plain text sensors, with the codes of `openapi.yaml`.

**Charge, always (18)**

| Key | Name | Topic | Type | Unit, conversion | Device class | State |
|---|---|---|---|---|---|---|
| `status` | Status | `status` | s | code | | |
| `charging` | Charging | `status` | b | on: `charging`; unknown: `unknown`; off: any other | `battery_charging` | |
| `problem` | Problem | `status` | b | on: `fault`; unknown: `unknown`; off: any other | `problem` | |
| `vehicle_connected` | Vehicle connected | `vehicle_connected` | b | | `plug` | |
| `pause_reason` | Pause reason | `pause_reason` | s | code of `paused_by`, or `none` | | |
| `resume_in` | Resumes in | `resume_in_s` | s | s | `duration` | |
| `closed_gates` | Closed gates | `closed_gates` | s | codes, or `none` | | |
| `fault_code` | Fault code | `fault_code` | s | number; unknown without a fault | | |
| `controller_link` | Controller link | `link` | s | code | | |
| `warnings` | Warnings | `warnings` | s | codes, or `none` | | |
| `current` | Current | `current_ma` | s | A, ÷1000 | `current` | m |
| `power` | Power | `power_w` | s | W | `power` | m |
| `voltage` | Voltage | `voltage_mv` | s | V, ÷1000 | `voltage` | m |
| `temperature` | Temperature | `temperature_ddegc` | s | °C, ÷10 | `temperature` | m |
| `session_energy` | Session energy | `session_wh` | s | kWh, ÷1000 | `energy` | ti |
| `session_charge_time` | Session charging time | `session_charge_time_s` | s | s | `duration` | |
| `total_energy` | Total energy | `total_wh` | s | kWh, ÷1000 | `energy` | ti |
| `wifi_signal` | Wi-Fi signal | `wifi_rssi_dbm` | s | dBm | `signal_strength` | m |

`problem` is a fault of the controller and nothing else. A warning, a closed gate or a lost link has its own entity.

**Limits and modes, always (15)**

| Key | Name | Topic | Commands off → on | Unit, conversion | Device class | Range, step |
|---|---|---|---|---|---|---|
| `charging_mode` | Charging mode | `mode` | s → select | code | | the modes the web page offers |
| `current_limit` | Current limit | `current_limit_ma` | s → number | A, ÷1000 | `current` | 6 to the installer maximum, 1 |
| `temporary_limit` | Temporary limit | `temporary_limit_ma` | s | A, ÷1000; 0: none | `current` | |
| `temporary_limit_left` | Temporary limit left | `temporary_limit_left_s` | s | s; 0: none; unknown: clock not set | `duration` | |
| `permitted_current` | Permitted current | `permitted_ma` | s | A, ÷1000 | `current` | |
| `limited_by` | Limited by | `limited_by` | s | code of `binding` | | |
| `installer_max_current` | Installer maximum | `installer_max_ma` | s | A, ÷1000 | `current` | |
| `boost` | Boost | `boost` | b | | | |
| `boost_time` | Boost time | `boost_left_s` | s → number | min, ÷60; 0: none; unknown: until unplugged | `duration` | 0 to 1440, 5 |
| `session_limit_kind` | Session limit | `session_limit_kind` | s | `energy`, `time` or `none` | | |
| `session_limit_energy` | Session energy limit | `session_limit_wh` | s → number | kWh, ÷1000; 0: none | `energy` | 0 to 200, 1 |
| `session_limit_energy_used` | Session energy limit used | `session_limit_used_wh` | s | kWh, ÷1000 | `energy` | |
| `session_limit_time` | Session time limit | `session_limit_s` | s → number | min, ÷60; 0: none | `duration` | 0 to 1440, 5 |
| `session_limit_time_used` | Session time limit used | `session_limit_used_s` | s | min, ÷60 | `duration` | |
| `session_limit_reached` | Session limit reached | `session_limit_reached` | b | | | |

**Options (16)**

| Key | Name | Topic | Type | Unit, conversion | Device class | State |
|---|---|---|---|---|---|---|
| `solar_state` | Solar state | `solar_state` | s | code | | |
| `solar_reason` | Solar reason | `solar_reason` | s | code, or `none` | | |
| `solar_hold_left` | Solar hold left | `solar_hold_left_s` | s | s | `duration` | |
| `solar_current` | Solar current | `solar_current_ma` | s | A, ÷1000; unknown while the sun does not decide | `current` | m |
| `solar_power` | Solar power for the car | `solar_power_w` | s | W | `power` | m |
| `battery_power` | Battery power | `battery_power_w` | s | W; positive: the battery supplies the house | `power` | m |
| `shedding_state` | Load shedding state | `shedding_state` | s | code | | |
| `shedding_reason` | Load shedding reason | `shedding_reason` | s | code, or `none` | | |
| `shedding_current` | Load shedding current | `shedding_current_ma` | s | A, ÷1000 | `current` | m |
| `shedding_power_limit` | Load shedding power limit | `shedding_power_limit_w` | s | W; unknown: none set | `power` | |
| `grid_power` | Grid power | `grid_power_w` | s | W; positive: import | `power` | m |
| `schedule_in_slot` | In a schedule slot | `schedule_in_slot` | b | | | |
| `schedule_goal_reached` | Schedule goal reached | `schedule_goal_reached` | b | | | |
| `schedule_goal` | Schedule goal | `schedule_goal_wh` | s | kWh, ÷1000; 0: none | `energy` | |
| `schedule_next_change` | Next schedule change | `schedule_next_change_s` | s | s; unknown: no change to come | `duration` | |
| `schedule_slots` | Schedule slots | `schedule_slots` | s | text, see the `mqtt` spec | | |

The first six exist while solar charging is on, the next four while load shedding is on, `grid_power` while either is on, the last five while the schedule is on.

**Actions, only with commands on, but `charge_enabled` (6)**

| Key | Name | Component | Command topic under `<base>/set/` |
|---|---|---|---|
| `charge_enabled` | Charge enabled | switch (binary sensor without commands), state on `<base>/charge_enabled` | `charge_enabled` (`ON`, `OFF`) |
| `boost_until_unplugged` | Boost until unplugged | button | `boost` |
| `stop_boost` | Stop Boost | button | `stop_boost` |
| `clear_session_limit` | Clear session limit | button | `clear_session_limit` |
| `temporary_limit_command` | Temporary limit command | text, no state topic (A21), pattern `^(0\|[0-9]{4,5} [0-9]{2,5})$` | `temporary_limit` |
| `command_refused` | Command refused | event, on `<base>/command_refused` | |

The five settings write to `mode`, `current_limit_ma`, `boost_s`, `session_limit_wh` and `session_limit_s`. With the switch, each of the 10 command topics has an entity: a card that knows only the device never needs the base topic.

**Ranges (A20).** 0, "none", is the lower bound of the last three numbers, below the least value their command accepts (15 min, 1 kWh, 5 min): a value in between is refused with its bounds. Every published value lies in its range (A26), with one exception: a limit raised just after the installer maximum was raised. So, with both options on, `current_limit_ma` waits while it is above the maximum last announced in this session, and until the first pass of the session. Below 6 A of installer maximum, `current_limit` stays a sensor.

**Charge enabled.** One switch instead of the buttons `pause` and `resume` (owner, 2026-12-26). `OFF` when only a resume, or leaving Off, lets the car charge: mode `off`, `paused_by` `user_pause` or `external`, or a reached session limit; `ON` otherwise, as the main button of the web page. Home Assistant is not optimistic, as the entity has a state topic: a refused `ON` leaves it off. Limit: the state document has no pause reason in `fault` or `disabled`, so a user pause or an external stop reads `ON` there until the status changes; no member was added to the HTTP API for it.

**Unknown values.** While `status` is `unknown`, these also read `None`: `charge_enabled`, `pause_reason`, `resume_in_s`, `vehicle_connected`, `current_ma`, `power_w`, `temperature_ddegc`, and, when the snapshot is stale, `voltage_mv`, `grid_power_w`, `solar_power_w` and `battery_power_w`. The settings, the energy and the times counted keep their value.

Reserved for `m3-vehicle-data`: `vehicle_soc`, `vehicle_range`, `vehicle_charge_time_left`, `vehicle_charge_limit`, `session_limit_soc`, `session_limit_range`. The four vehicle values are optional and independent (owner): some cars publish only the state of charge. An entity will exist only for a value that has a source, and a limit only with its value.

### D4. Commands
- One subscription, `<base>/set/+`, only with the option on. Measurement topics are never under the base topic (existing validation), so the two never mix.
- `api::mqtt::command` holds the whole admission, pure: topic suffix, payload, retain flag, option, session revision, stored revision and time in; an `Admitted` command or a refusal out. `Admitted` has a private constructor and is the only thing `mqtt.rs` can submit, so INV1, INV2, INV3 and INV6 are tested on the code that runs. It copies nothing from the receive buffer.
- `mqtt.rs` awaits `command_path::submit` in the session loop. Order is kept with no queue. The wait is short (task 3.4, emulator: median 0.2 ms, max 0.33 ms), and 1,050 ms at worst when core 1 is stalled (A6); measurement messages wait in TCP meanwhile.
- The stored revision is read for the admission itself, with no `.await` between it and `SLOTS.submit`. If it moved, the command is dropped: `select` looks at a received message before the wake of a store (A24), so the look at the top of the loop is not enough. A command already queued on core 1 when the option is stored off may still run.
- One handler serves every place that receives messages, the subscription steps included. `set/` and `homeassistant/status` never count as unknown topics, except an unknown name under `set/`.
- At most 4 commands per 1,000 ms, else refused as busy without waiting: a flood then costs a parse per message and never a wait. A pause (`OFF` on `charge_enabled`) and mode `off` have a count of 4 of their own, so a slider that sends many limits never makes a stop refused. The refusals of stops are reported apart too, one per 1,000 ms for each kind. An invalid payload takes no place in either count, and its refusal is reported with the other commands, not the stops, also on `charge_enabled`: what it asked is not known.
- `SLOTS` goes from 4 to 5 (A7). The fifth place takes only a stop, a pause or mode `off`, over HTTP as over MQTT: other commands waiting never make one busy.
- `set/+` is subscribed with Retain As Published under MQTT 5, so a command published with the retain flag is dropped even when it arrives live (A8). The command channel takes its size from it; `KEPT_PUTS` becomes its own constant, 4: it bounds the kept answers of PUTs, which MQTT never makes.
- `0` on a session limit topic reads the kind in force from the snapshot. A change between the read and the command can at worst remove a limit set in the same instant.
- Refusals: `command_refused`, a JSON object, because the event entity of Home Assistant needs one. It is an output only; inputs stay raw values. It carries the fields of the HTTP answer, `gates` included; no answer in time is `outcome_unknown`.
- After an accepted command, the setting topics are free of the 5 s limit once, so that a slider does not jump back. They are looked at once per second, and at once when a command is accepted: the 1 s of the rate window and the 1 s of the look-up added up to 2.01 s once at L2. A burst of commands still costs one message per topic and second.

*Rejected:* a queue drained by a second task (static RAM, order across tasks, one more owner of the commands). Commands at QoS 1: a duplicate would restart the count of a session limit.

Flood of 220 commands per second for 60 s during a charge (3.4, L2): 240 run, oldest meter value 0.18 s at its decoding, worst RAPI gap 1,045 ms, a `pause` sent in the flood reaches `$FS` in 108 ms, load shedding active throughout, no stop refused.

### D5. When messages are published
**Session order.** The measurement topics are subscribed first; the session is then `connected`. The first round of values follows, `status` first, then `online`, 10 s after the subscriptions at the latest (plus the publish under way at that time: 10.5 s measured with a slow broker, 15 s at the write timeout), then the pass. Home Assistant keeps the last state of an entity that is unavailable: with `online` first, as today, it could show "paused" from before the cut while the car charges. `set/+` and `homeassistant/status`, each only with its option on, are subscribed after that, from the main loop. A refusal of either is recorded as last error `refused` and the session goes on without it: no reconnection, and the meter values that load shedding needs keep coming (A17). For `set/+`, the status also says `commands_refused`, until the session ends or the broker accepts it late. No answer in 10 s counts as refused. A refused subscription maps to `refused` whatever its code, never to `refused_auth`. A refused measurement topic still ends the session, as today.

**Loop turn.** Received messages are read until `poll()` has none left, with a yield every 8. Only then, or after 1,000 ms of reading without a pause, one message is published, value or announcement, at least 50 ms after the end of the previous one (held in 2.3: oldest meter value 0.08 s, and 0.58 s with a broker that acknowledges after 500 ms). Among the topics due, the one published longest ago goes first, `status` excepted: in table order, a few busy topics would starve the others when the broker takes about 1 s per message. A reading is stamped when it is decoded: if messages were left to pile up at the broker, an old meter value would pass for a fresh one, and commands would wait with it. Each publish waits for the broker (A23), so 47 values in a row, as `publish_due` does today with 5, would stop the reading of measurements for as long. While something is due, the turn does not wait for input: `select(poll(), ready)`, `poll()` first. Not `drive()`, which reads nothing (A24).

**Pass.** It writes every row of the entity table, either its message or an empty one. It starts once the two subscriptions are answered, on a live `online` on `homeassistant/status`, and on a change of the inputs of the table (options, commands, installer maximum). At most one pass per 10 s; a request in between waits.

Every value is published again at the end of the pass and once more 10 s later, at the usual rate: `status` and a setting that has just changed keep their turn, which a plain reset of the scheduler took from them. Home Assistant subscribes to a value only after it has processed the entity, and the values are not retained.

Announcements are retained: the entities survive a restart of Home Assistant while the charger is off. The price is what remains on the broker when Nova never comes back (R3).

**Message.** The base topic is written once, as `~` (A22, A25). The device link is `http://<host name>.local`, with the host name in force, not one stored for the next restart. A discovery topic is up to 74 B: it has its own buffer, since `topic_under` cuts at 64 B without a word.

### D6. Removal
Turning the option off sets a flag in RAM; the next session runs one pass of empty messages and clears it when the pass is complete. A restart in between leaves the announcements; turning the option on and off again removes them. No flash write for that.

### D7. Record
Version 5 of the MQTT record: v4 plus two booleans, always written. `MqttSettings::newest_version` and its tests go away (`Installer` keeps its own): an MQTT record was written in an older version only so that the previous image could read it, and the owner does not want that kept up (2026-12-25: no firmware is published). Versions 1 to 4 are still read.

The automatic rollback of a new image that fails its first 30 s is not affected: every MQTT store is refused before the image mark, so the image it returns to finds the record it wrote.

The two bytes count in `mqtt_record_len`: everything at its longest is 98 B too long instead of 96. A v4 record of 559 or 560 B, every text near its bound, is still read, but the next store asks for a shorter text (422 with `over_bytes`). Accepted.

A base topic `homeassistant`, or under it, is refused when the connection is stored: Nova's `status` would land, retained, on the start topic of Home Assistant. So is one whose last level is `set`: under `<base of another charger>/set`, its own `mode` and `current_limit_ma` would be commands for that charger. A record that already holds one is still read.

### D8. Budgets
| Resource | Bound |
|---|---|
| Flash, `release esp32` | +31,000 B at most for the whole change, UI included (raised from 20,000 B by the owner, 2026-12-25, after D11). Above it: stop and ask the owner |
| Static RAM, esp32 | +624 B, as built; the hard rule is the 32,768 B floor of the main stack |
| Session heap | +600 B, in the future only (raised from 512 B by the owner, 2026-12-25) |
| Largest announcement, its topic included, 32 B base topic and host name | 900 B, asserted at L1 for every row |
| UI | the budget of `web-ui`, reported with `tools/ui-size.sh` |

Measured with everything in (4.3, L2 and `release esp32`):

| Resource | Figure |
|---|---|
| Flash | 1,358,096 B: +23,168 B, 14,768 B under the gate |
| Static RAM | +624 B; 416 B left above the floor of the main stack |
| Session heap | 6,536 B, for a bound of 7,056 B |
| `min_free` with MQTT, both options on, two event streams and an upload | 55,184 B |
| Main stack used | 22,940 B, for a bound of 24,576 B |
| Pass | 61 messages in 5.0 to 5.4 s; 9.1 s from the first message of the session on a broker that sends nothing |
| Oldest meter value during a pass | 0.08 s, 1.08 s in one run, for a bound of 2 s |
| Worst RAPI gap during a pass | 1,042 ms |

### D9. What the owner's Home Assistant sees
Nothing until the option is turned on. No local Home Assistant is set up (owner, 2026-12-25): the checks against a real one are made on the owner's, in group 7, and turning the option on there is theirs to decide. Before that, the announcements are checked at L1 (fields, sizes) and at L2 (a test client on the broker of the suite), and the facts about Home Assistant come from its source and documentation.

### D10. Owner's agreement
2026-12-25: the owner agrees to the proposal and to the list of entities. Schedule slots are shown, not edited, over MQTT. The design review then added four entities: `schedule_slots`, `schedule_goal`, `solar_hold_left` and `temporary_limit_command`.

2026-12-26: checked on the owner's Home Assistant 2026.12.3, build 252d268 (tasks, group 7).

### D11. Results of the probe (0.1)
| Resource | Measured, MQTT part only | Bound at the time |
|---|---|---|
| Flash, `release esp32` | +20,576 B; 24,400 to 27,900 B for the whole change (A18) | +20,000 B: exceeded |
| Static RAM, esp32 | +352 B | +600 B, raised from +400 in group 3: the rate counts and the refusals outlive a session. The hard rule stays the 32,768 B floor of the main stack, which had 1,040 B to spare |
| Session heap | +544 B; about +580 B at the end | +512 B: exceeded by about 70 B, with `min_free` at 54,720 B for a floor of 32,768 B |
| Largest announcement, topic included | 844 B | 900 B |

Fewer entities would not help: 20 rows less save 1,200 B. The owner raised both bounds on 2026-12-25 and keeps the full list.

Two points found on the way: core 0 has no Unix time for `temporary_limit_left_s` (an accessor on the clock anchor, `config/src/clock.rs:160`), and the 8 B of `Last` need one flag more for the charging time that is due when the charge starts or stops.

## Failure modes

| Step | Event | Behaviour |
|---|---|---|
| Command received | session lost before the answer | the future is dropped: not yet run, it is never applied; already run, it stays applied and the state shows it |
| Command received | core 1 stalled | refused as `outcome_unknown` after 1,050 ms (`Slots::run` refuses it later) |
| Command received | factory reset holds the latch | refused as busy |
| Command received | settings stored in the same turn | dropped: the revision is read again just before `submit` (D4) |
| Command received | subscription steps not finished | same handler, same rules (D4) |
| Broker replays an old command | reconnection | dropped: retain flag set (A8), clean session (A9) |
| Broker replays an old command | a bridge between two brokers reconnects | MQTT 5: dropped, the flag is kept (A8). MQTT 3.1.1: applied as live; the guide says never to retain a command |
| Commands received | core 1 stalled for several seconds | each waits 1,050 ms, so the next ones wait in TCP, and meter values behind them are stamped late by as much. The places fill up and even a stop is busy: core 1 does not act then anyway, and its watchdog restarts it after 8 s |
| Command delayed in the network or at the broker | up to 45 s on a silent link; not bounded by Nova while the broker still delivers | applied late: a late `resume` can undo a newer pause made on the web page. The reading rule of D5 keeps Nova from adding to the delay; the state shows the result. Accepted, said to the owner |
| Command lost in the network | QoS 0 | no refusal comes: only `status` tells. Said in the guide |
| Command sent just after `online` | `set/+` is subscribed one publish turn later | lost without a refusal, a stop included: about 50 ms and one round trip, about 1 s more while messages keep arriving. Same after commands are turned off, until the pass has removed the buttons. As for a lost command, `status` tells |
| Message above 512 B on `set/+`, MQTT 3.1.1 | sent on purpose or by mistake | ends the session, as on a measurement topic today; if retained, each session. Load shedding falls back, the status shows the error; the guide says to clear the topic |
| Either option stored | new settings | every reading is cleared, as for any MQTT setting: with load shedding on, the fallback applies until fresh readings come, and with "stop" the charge pauses. Said in the guide |
| Pass under way | cut, or upload | the next session starts a full pass; every row is idempotent |
| Pass under way | option changes | the inputs differ at the end: another pass |
| Pass under way | installer maximum lowered | the pass may still announce the former maximum; the next one, 10 s later at the earliest, corrects it, or the next session if the link is down. A limit above the maximum in force is refused as `limit_out_of_range` all the same |
| Home Assistant restarts in a loop | many `online` | one pass per 10 s at most |
| Access rules refuse `set/+` | A17 | the session goes on: values are read and published, no command arrives. The MQTT section says so; the guide lists the topics to allow |
| Access rules refuse `homeassistant/status` | A17 | the session goes on. After a restart of Home Assistant the values come back at their refresh, within 60 s |
| The broker drops the connection instead of refusing | a few brokers | reconnection with the backoff, as after any loss: load shedding falls back. The guide says to turn the option off or allow the topics |
| Values and announcements due while measurements arrive | A23 | received messages first, then one publish: a measurement waits for one publish, not for 47 |
| Solar, schedule or shedding turned off | rows no longer apply | removed at the next pass |
| Controller link down | values stale | `None`, `status` `unknown` |

## Invariants (property tests)

- INV1: no message on a measurement topic, `homeassistant/status` or an unknown topic yields a command.
- INV2: no retained message yields a command.
- INV3: over any second, at most 4 stops (a pause, mode `off`) and 4 other commands reach `submit`, and no number of other commands, over MQTT or HTTP, makes a stop refused while core 1 runs.
- INV4: for any inputs, each key is announced by at most one component, and every other component of it is emptied in the same pass.
- INV5: every announcement is valid JSON within the bound of D8, whatever the host name and base topic allowed by validation.
- INV6: no command is submitted under a settings revision older than the stored one.
- INV7: every value published on the topic of a number is `None` or within the range last announced in the session.

## Risks / Trade-offs

- [R1] Anyone who can publish on the broker controls the charge, without TLS until M6 → off by default, said beside the checkbox, installer settings out of reach.
- [R2] Flash: after this change 7,000 to 13,500 B may remain for `m3-vehicle-data` and M4 → budget D8; to be settled with the owner before `m3-vehicle-data`: a smaller TLS reserve (200,000 B today) or the UI in the file system partition.
- [R3] Announcements remain when MQTT is turned off, the broker or the unit is replaced, or after a factory reset → the UI warns; deleting the device in Home Assistant clears them.
- [R4] `current_ma` and the others now publish `None` instead of nothing. A client that reads them as numbers must accept it → no released version yet; stated in `api/mqtt.md`.
- [R5] More values recorded by Home Assistant → 5 s and 60 s limits, unchanged values sent once a minute.
- [R6] Turning commands on or off replaces six entities by others with the same key (A12): their names chosen by the user and the automations that use them are lost → said in the guide; the card is not affected (D3).
- [R8] A session limit sent again, even with the same value, starts its count again, as over HTTP: an automation that repeats it every minute never reaches it → said in the spec and the guide.
- [R9] Flash wear by an automation: a limit changed every second gives 12 to 29 years, modes toggled at the worst rate 1 to 2.4 years (measured in `m2-schedule-boost`) → same write limits as HTTP; the guide advises against switching the mode all the time.
- [R7] `default_entity_id` is recent; an older Home Assistant builds the entity id from the names → no effect on the card (D3).

## Migration Plan

An update changes nothing visible: both options are off, the five topics keep their names, and the stored MQTT settings are read as they are. Going back by hand to an older image is not supported.

## Design review

By a fresh `architect`, 2026-12-25. What each finding led to:

- B1 refused subscription cuts the meter values → D5 "Session order", `commands_refused`, two failure rows.
- B2 temporary limit and slots out of reach of the card → `temporary_limit_command`, `schedule_slots`.
- M1 templates on `None` → D2, one guard in every conversion.
- M2 many publishes in a row → D5 "Loop turn".
- M3 pass stuck on a quiet broker → D5 "Loop turn". The review proposed `drive()`; it reads nothing from the socket (A24), so `select` with `poll()` first replaces it.
- M4 command applied after the option is off → D4, INV6.
- M5 commands during the subscription steps → D4, one handler.
- M6 fifth slot → D4, the channel follows `SLOTS`, `KEPT_PUTS` stays 4.
- M7 units and meanings → the tables of D3, and the ranges (A20, INV7).
- M8 long base topics → `~` in D5.
- Minor 1 discovery topic buffer → D5. 2 time in ms → D2. 3 and 4 wording of the option and of the removal → `home-assistant-discovery`. 5 base topic `homeassistant` → D7. 6 `gates`, `outcome_unknown` → D4. 7 new entity when commands change → R6. 8 device link → D5. 9 slider → D4. 10 texts → D7 and "Workflow follow-up".
- Minor 11 → `schedule_goal` and `solar_hold_left` added, both on the main page; the rest in Non-Goals.
- Scenarios without a task → tasks 3.1 to 3.3, 4.1 and 4.3; "Factory reset under way" is now L1.

## Safety review

By `safety-reviewer`, 2026-12-25: approved after corrections, none blocking. What each finding led to:

- M1 a stop refused by the rate bound → D4, its own count and its own report; INV3.
- M2 old meter values taken for fresh → D5 "Loop turn"; the age of a value at its decoding is asserted in 2.3 and 3.4.
- M3 old state shown after a cut → D5 "Session order", `online` after the values.
- M4 tests that could pass with INV2 or INV6 broken → `Admitted` in D4, tasks 3.1 and 3.3.
- Minor 1 → A7. 2 and 4 → D5. 3 and 8 → failure rows. 5 → `mqtt-control`. 6 → R8. 7 → D7. 9 → R9.
