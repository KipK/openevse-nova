# Nova MQTT contract

What Nova publishes over MQTT, the commands it accepts and the entities it announces to Home
Assistant, for people who write a card or an automation. It goes with [`openapi.yaml`](openapi.yaml): the values and codes are those of the state
document of the HTTP API (`GET /api/v1/state`), and the lists of codes are the schemas of that file.

`<base>` is the base topic of the MQTT settings.

## Connection

The connection is clear, or encrypted with the MQTT setting `tls` (off by default), on the
configured port. Encrypted means TLS 1.3 only: Nova sends CONNECT once the broker is verified, and
never falls back to a clear connection. A clear and an encrypted session carry the same topics,
payloads, commands and announcements.

- A broker certificate stored with `PUT installer/mqtt/certificate` is the only thing then trusted:
  as the authority that signed the broker's certificate, or as that certificate itself, whose name
  and dates are not checked then. With none stored, Let's Encrypt is trusted.
- Accepted keys: ECDSA P-256 and P-384, RSA 2048 to 4096 bits. The broker asks for no client
  certificate, and sends a short chain: Nova asks for records of 4,096 bytes, and a chain above
  about 4,000 bytes is refused.
- The name or address of the setting `host` must be in the broker's certificate.
- `status.last_error` tells the failures apart: `tls_certificate` and `clock_not_set` (dates to
  check, no time yet) are tried again after 60 s, or within 5 s of the clock being set;
  `tls_handshake` after the usual delays.
- Turning `tls` off while a password is stored needs `password` again. Storing or removing the
  certificate always needs an installer session, and ends the MQTT session.
- No encrypted connection is opened while an updated image is not confirmed, nor for 5 minutes after
  a reset during an attempt, or in the first minute of a session, so that a broker cannot make Nova
  reset in a loop. New MQTT settings or a new certificate end that wait.

## Topics

Each value has its own topic under `<base>/`. The payload is raw text, never JSON.

### Publication

- QoS 0. Only `status` is retained.
- A topic is published when its value changes, at most once every 5 seconds, and again 60 seconds
  after its last publication. After an accepted command, the topics marked "Setting" do not wait
  for those 5 seconds, once.
- A value that is unknown or too old is `None`.
- A **remaining time** (column "Update") is published when it starts, when it ends, when its
  expected end moves by more than 5 seconds, and every 60 seconds. It is `0` while nothing runs, but
  `vehicle_charge_time_left_s` is then `None`. Do not expect one message per second: count down
  yourself.
- A **charging time** is published once every 60 seconds, when the charge starts or stops, and when
  its count goes down.
- A topic of an option is published only while that option is on, and a topic about the vehicle only
  while its value has a source, MQTT or HTTP (column "Published while").
- When Nova connects, `status` is the first of the values.

### Formats

- Numbers are decimal integers in the unit of the "Unit" column. A negative number starts with `-`.
- `vehicle_range` and `session_limit_range` are in the unit the installer chose for the range, km or
  mi: that of their entities, and of the members of `vehicle` in `GET /api/v1/state`.
- True or false values are `ON` or `OFF`.
- A list is codes separated by commas, or `none`. It is at most 255 bytes: codes that do not fit
  are replaced by a final `more`.
- Schedule slots are one line, the stored slots in their order, separated by commas. A slot is the
  days it starts, as digits from 1 (Monday) to 7 (Sunday), one space, then its local start and end
  as `HH:MM-HH:MM`. An end that is not after the start is on the next day. Example:
  `12345 22:00-06:00,67 00:00-00:00`. Without any slot: `none`.

`charge_enabled` is `OFF` while only a resume, a permission, or leaving mode Off, lets the car
charge: mode `off`, a user pause, a reached session limit, a badge needed (`rfid` in
`closed_gates`), or a wait for a manual start (`manual_start` in `closed_gates`). It is `ON`
otherwise, also while Nova waits by itself (another closed gate, minimum off time, schedule, sun). While `status` is `fault` or `disabled` there
is no pause reason: a user pause then reads `ON`. While a badge is needed, `ON` is
refused (`gate_closed`) unless the installer allowed starting without a badge.

With the manual start on (`manual_start` of `installer/wake`), a car waits in mode Normal until it is
started, and a live `ON` on `charge_enabled` starts it, as the resume of the API does. It is accepted
while `vehicle_connected` is `None` too, and refused (`gate_closed`) once no vehicle is known to be
connected. A retained `ON` is ignored, as every retained command.

`rfid` and `remote_start` are the members of the same name in `GET /api/v1/state`. While a badge is
needed, an `ON` on `charge_enabled` stands for one only when `remote_start` is `ON`, `rfid` is
`waiting` or `unknown_badge`, `vehicle_connected` is `ON` and `mode` is not `off`. As any resume, it
also ends a reached session limit, and Nova can still refuse it (`mode_off`, `gate_closed`,
`too_soon`). No topic holds the number or the name of a badge.

While `status` is `unknown`, `charge_enabled`, `pause_reason`, `resume_in_s`, `vehicle_connected`, `current_ma`,
`power_w` and `temperature_ddegc` are `None`. So are `voltage_mv`, `grid_power_w`,
`solar_power_w` and `battery_power_w` when Nova's charger data is out of date. The settings, the
energy and the times counted keep their value.

The values of the vehicle are those that its own messages or HTTP reports brought to Nova. One is
`None` until it arrives, when it is not a valid number, and 24 hours after the last one.

### List

| Topic | Unit | Values | Published while | Update | Setting |
|---|---|---|---|---|---|
| `status` | | code: `components.schemas.Status`, `kind` | always | value | |
| `pause_reason` | | code: `components.schemas.Status`, `paused_by`; `none` when not paused | always | value | |
| `charge_enabled` | | `ON`, `OFF`, `None`, see "Formats" | always | value | yes |
| `resume_in_s` | s | time until a pending resume | always | remaining time | |
| `vehicle_connected` | | `ON`, `OFF`, `None` | always | value | |
| `closed_gates` | | list of `components.schemas.Gate` | always | value | |
| `fault_code` | | controller state code; `None` without a fault | always | value | |
| `link` | | code: `components.schemas.LinkStatus` | always | value | |
| `warnings` | | list of `components.schemas.StateWarning` | always | value | |
| `current_ma` | mA | number | always | value | |
| `power_w` | W | number | always | value | |
| `voltage_mv` | mV | number | always | value | |
| `temperature_ddegc` | 0.1 °C | number | always | value | |
| `session_wh` | Wh | energy of the session | always | value | |
| `session_charge_time_s` | s | charging time of the session | always | charging time | |
| `total_wh` | Wh | energy since the meter started | always | value | |
| `wifi_rssi_dbm` | dBm | Wi-Fi signal | always | value | |
| `mode` | | code: `components.schemas.Mode` | always | value | yes |
| `current_limit_ma` | mA | permanent current limit | always | value | yes |
| `temporary_limit_ma` | mA | temporary limit; `0`: none | always | value | yes |
| `temporary_limit_left_s` | s | `0`: none; `None`: the clock is not set | always | remaining time | yes |
| `permitted_ma` | mA | current permitted now, in whole amperes | always | value | |
| `limited_by` | | code: `components.schemas.CapSource` | always | value | |
| `installer_max_ma` | mA | installer maximum; `0` before commissioning | always | value | |
| `boost` | | `ON`, `OFF` | always | value | yes |
| `boost_left_s` | s | `0`: no Boost; `None`: until the vehicle is unplugged | always | remaining time | yes |
| `session_limit_kind` | | `energy`, `time`, `soc`, `range` or `none` | always | value | yes |
| `session_limit_wh` | Wh | energy limit of the session; `0`: none | always | value | yes |
| `session_limit_used_wh` | Wh | counted towards that limit | always | value | |
| `session_limit_s` | s | time limit of the session; `0`: none | always | value | yes |
| `session_limit_used_s` | s | counted towards that limit | always | charging time | |
| `session_limit_reached` | | `ON`, `OFF` | always | value | |
| `solar_state` | | code: `components.schemas.Solar`, `state` | solar charging | value | |
| `solar_reason` | | code: `components.schemas.Solar`, `reason`; `none` | solar charging | value | |
| `solar_hold_left_s` | s | time left of the hold | solar charging | remaining time | |
| `solar_current_ma` | mA | current the sun allows, in whole amperes; `None` while the sun does not decide | solar charging | value | |
| `solar_power_w` | W | solar power for the car | solar charging | value | |
| `battery_power_w` | W | positive: the battery supplies the house | solar charging | value | |
| `shedding_state` | | code: `components.schemas.Shedding`, `state` | load shedding | value | |
| `shedding_reason` | | code: `components.schemas.Shedding`, `reason`; `none` | load shedding | value | |
| `shedding_current_ma` | mA | current that load shedding allows, in whole amperes | load shedding | value | |
| `shedding_power_limit_w` | W | power limit in force; `None`: none set | load shedding | value | |
| `grid_power_w` | W | positive: import from the grid | solar charging or load shedding | value | |
| `schedule_in_slot` | | `ON`, `OFF`; `OFF` during the random delay of a start; `None` while the time is unknown | schedule | value | |
| `schedule_goal_reached` | | `ON`, `OFF` | schedule | value | |
| `schedule_goal_wh` | Wh | energy goal; `0`: none | schedule | value | |
| `schedule_next_change_s` | s | time until a slot starts or ends, to the minute (before a slot and during the random delay of its start: until the delay ends), as wall-clock time: a change to or from daylight saving time in between is not counted; `None`: no change to come, or the time is unknown | schedule | remaining time | |
| `schedule_slots` | | schedule slots, see "Formats" | schedule | value | |
| `rfid` | | code: `components.schemas.State`, `rfid`; see "Formats" | badge required | value | |
| `remote_start` | | `ON`, `OFF`: the installer allows a start without a badge | badge required | value | |
| `vehicle_soc_pct` | % | state of charge of the vehicle | state of charge source set | value | |
| `vehicle_range` | km or mi | range of the vehicle | range source set | value | |
| `vehicle_charge_time_left_s` | s | charge time left that the vehicle tells; `None`: not known, or over | charge time left source set | remaining time | |
| `vehicle_charge_limit_pct` | % | charge limit set in the vehicle, only shown | charge limit source set | value | |
| `session_limit_soc_pct` | % | session limit by state of charge; `0`: none | state of charge source set | value | yes |
| `session_limit_range` | km or mi | session limit by range; `0`: none; `None`: a limit in the other unit | range source set | value | yes |

## Inputs

The topics that Nova reads for the meter, the battery, the panels and the vehicle are chosen in the
settings (`/api/v1/installer/measurements` and `/api/v1/installer/vehicle` of `openapi.yaml`), each a
raw number at QoS 0. One is not a number.

### The "limit exceeded" signal

`grid_overrun_topic`, from whoever measures the supply. It can only lower the current, and never
replaces a power reading.

- Payload: `on`, `true`, `1`, `off`, `false` or `0`, in any letter case, spaces and line ends around
  it ignored, at most 32 bytes. Anything else (`unavailable`, `unknown`, JSON) is an error, which
  ends the signal.
- While it is on, a reading over the limit lowers the current by the exact amount. Without one after
  the delay (15 s, 10 to 60), the charge goes to 6 A. After the same delay again it pauses, unless
  the meter is live. Nothing rises while it is on. `shedding_reason` is then `overrun_signal`.
- A retained message is dropped, whatever "use retained values" says.
- An on counts for 900 s. Send the signal with every meter message, on and off alike, not retained,
  from the message of the device that measures. Do not repeat the last state from a timer: a sensor
  that died while on would stay on.

## Commands

Nova accepts commands only while the installer option "accept commands" is on. It then subscribes to
`<base>/set/+`. A command does what the same request of the HTTP API does, with the same limits and
the same refusals: `POST /api/v1/commands/...` of `openapi.yaml`.

### Sending

- One raw value per topic, never JSON: decimal digits for a number, `PRESS` for an action, `ON`
  or `OFF` for `charge_enabled`. Spaces and
  line ends around it are ignored. A payload has at most 32 bytes, with them.
- Never set the retain flag. Nova drops a retained command, whatever the option "use retained
  values". With MQTT 3.1.1, a broker sends the flag only at the subscription: a command retained while
  Nova is connected acts, and a bridge between two brokers can deliver an old one as new when it
  reconnects.
- Use QoS 0. Nova keeps no command for later: one sent while it is away, or while its MQTT settings
  are saved, is lost without a refusal.
- Commands apply in the order received. In any second, Nova applies at most 4 stops (`OFF` on
  `charge_enabled`, and `off` on `mode`) and at most 4 other commands. The others are refused as `busy`.
- To know whether a command was applied, look at the state topics, not at the command.
- A session limit sent again starts its count again, even with the same value. One by state of charge
  or range counts nothing: sent again with the same value once it is reached, it changes nothing and
  the charge stays paused.
- A limit by state of charge or range needs the value of the vehicle: without it the command is refused
  as `vehicle_value_unavailable`. A limit sent again once it is reached is not refused, and neither is
  a `0`.

### List

| Topic under `<base>/set/` | Payload | Same as `commands/...` | `0` |
|---|---|---|---|
| `mode` | code: `components.schemas.Mode` | `mode` | |
| `current_limit_ma` | number, mA | `permanent-limit` | |
| `temporary_limit` | number, mA, one space, number, s | `temporary-limit` | clears the temporary limit |
| `boost_s` | number, s | `boost` | stops the Boost |
| `session_limit_wh` | number, Wh | `session-limit` | clears a limit in energy, no other |
| `session_limit_s` | number, s | `session-limit` | clears a limit in time, no other |
| `session_limit_soc_pct` | number, % | `session-limit` | clears a limit by state of charge, no other |
| `session_limit_range` | number, km or mi | `session-limit` | clears a limit by range, in km or mi, no other |
| `charge_enabled` | `ON`, `OFF`: resume, pause | `resume`, `pause` | |
| `boost` | `PRESS`: until the vehicle is unplugged | `boost` | |
| `stop_boost` | `PRESS` | `stop-boost` | |
| `clear_session_limit` | `PRESS` | `clear-session-limit` | |

Example: `8000 7200` on `<base>/set/temporary_limit` allows 8 A for two hours. A `0` with nothing to
remove is accepted and changes nothing.

### Refusals

A refused command changes nothing, and Nova publishes why on `<base>/command_refused`, QoS 0, not
retained:

```json
{"event_type":"refused","command":"charge_enabled","reason":"too_soon","retry_after_s":20}
```

- `command` is the topic under `<base>/set/`.
- `reason` is `invalid_payload`, or the `code` of the HTTP error (`components.schemas.Error`).
  `outcome_unknown` means that the charger did not answer in time: the command will not be applied
  later.
- After `busy` or `outcome_unknown` on a stop (`OFF` on `charge_enabled`, or `off` on `mode`), look at `status`, and send
  the stop again if the charge goes on.
- The other members are those of the HTTP error: `min_ma` and `max_ma`, `min_s` and `max_s`, `min_wh`
  and `max_wh`, `min_pct` and `max_pct`, `min_km` and `max_km` or `min_mi` and `max_mi`,
  `retry_after_s`, `gates`.
- In any second, at most one refusal of a stop and one of another command are published: the latest.
- An unknown name under `<base>/set/` and a retained command are ignored without a refusal.

## Entities

With the installer option "Home Assistant" on, Nova announces its entities through the MQTT
discovery of Home Assistant: one retained message per entity on
`homeassistant/<component>/nova_<mac>/<key>/config`, where `<mac>` is the factory MAC address, 12
lower-case hex digits. All entities belong to one device: identifier `nova_<mac>`, manufacturer
`OpenEVSE`, model `Nova`, the host name as its name. They are unavailable while `<base>/availability`
is `offline`.

### Identifiers

The unique id of an entity is `nova_<mac>_<key>`. A key has one meaning and one unit, whether its
entity can be written or not; it never changes, and a released key is never used again. Only
`vehicle_range` and `session_limit_range` have the unit chosen for the range, km or mi: read it from
the entity. A key does not depend on the host name, the base topic, the language or the name of the
entity. The entity id that Nova suggests is `<component>.nova_<last 6 digits of mac>_<key>`; the user
can change it.

Names are in English. A state that is a code is the code of the HTTP API.

### Lookup for a card

1. List the devices of the MQTT integration with manufacturer `OpenEVSE` and model `Nova`.
2. Read the entities of the chosen device from the entity registry, with their unique ids
   (`config/entity_registry/get_entries`, which needs no administrator account).
3. Remove the prefix `nova_<mac>_` from a unique id: what remains is the key, whatever the domain of
   the entity.

Never parse a name or an entity id: the user can change them. A key that is missing means that the
entity does not apply now.

### Publication of the announcements

- Nova publishes all of them after each connection, when Home Assistant publishes `online` on
  `homeassistant/status`, and when the installer maximum, the set of options, the topics set for the
  vehicle or the unit of the range change, at most once
  every 10 seconds. The values follow each time.
- An entity that does not apply is removed with an empty retained message.
- Turning "Home Assistant" off, with MQTT still enabled, removes all of them at the next connection,
  unless Nova restarts before that.

### List

"Component" names two platforms for a setting: the first without "accept commands", the second with
it: `charge_enabled` is a binary sensor or a switch. A button, a text and an event exist only with "accept commands". With less than 6 A of installer
maximum, `current_limit` stays a sensor. The command topic is under `<base>/set/`, see "Commands".
The conversion is made by the template of the entity: the topic keeps the unit its name ends with.
`None` stays unknown. A number reads `0` when nothing is set.

The modes offered are `normal`, `off`, `solar` while solar charging is on, and `scheduled` while the
schedule is on; the mode in force is always offered.

| Key | Name | Component | State topic | Unit | Conversion | Device class | State class | Command topic | Range or payload | Announced while |
|---|---|---|---|---|---|---|---|---|---|---|
| `status` | Status | sensor | `status` | |  | |  | |  | always |
| `current_limit` | Current limit | sensor, number | `current_limit_ma` | A | ÷1000 | `current` | | `current_limit_ma` | 6 to the installer maximum, step 1 | always |
| `charging` | Charging | binary sensor | `status` | | on: `charging` | `battery_charging` | |  | | always |
| `problem` | Problem | binary sensor | `status` | | on: `fault` | `problem` | |  | | always |
| `vehicle_connected` | Vehicle connected | binary sensor | `vehicle_connected` | |  | `plug` | |  | | always |
| `pause_reason` | Pause reason | sensor | `pause_reason` | |  | |  | |  | always |
| `resume_in` | Resumes in | sensor | `resume_in_s` | s | | `duration` | |  | | always |
| `closed_gates` | Closed gates | sensor | `closed_gates` | |  | |  | |  | always |
| `fault_code` | Fault code | sensor | `fault_code` | |  | |  | |  | always |
| `controller_link` | Controller link | sensor | `link` | |  | |  | |  | always |
| `warnings` | Warnings | sensor | `warnings` | |  | |  | |  | always |
| `current` | Current | sensor | `current_ma` | A | ÷1000 | `current` | `measurement` | |  | always |
| `power` | Power | sensor | `power_w` | W | | `power` | `measurement` | |  | always |
| `voltage` | Voltage | sensor | `voltage_mv` | V | ÷1000 | `voltage` | `measurement` | |  | always |
| `temperature` | Temperature | sensor | `temperature_ddegc` | °C | ÷10 | `temperature` | `measurement` | |  | always |
| `session_energy` | Session energy | sensor | `session_wh` | kWh | ÷1000 | `energy` | `total_increasing` | |  | always |
| `session_charge_time` | Session charging time | sensor | `session_charge_time_s` | s | | `duration` | |  | | always |
| `total_energy` | Total energy | sensor | `total_wh` | kWh | ÷1000 | `energy` | `total_increasing` | |  | always |
| `wifi_signal` | Wi-Fi signal | sensor | `wifi_rssi_dbm` | dBm | | `signal_strength` | `measurement` | |  | always |
| `charging_mode` | Charging mode | sensor, select | `mode` | |  | |  | `mode` | the modes offered | always |
| `temporary_limit` | Temporary limit | sensor | `temporary_limit_ma` | A | ÷1000 | `current` | |  | | always |
| `temporary_limit_left` | Temporary limit left | sensor | `temporary_limit_left_s` | s | | `duration` | |  | | always |
| `permitted_current` | Permitted current | sensor | `permitted_ma` | A | ÷1000 | `current` | |  | | always |
| `limited_by` | Limited by | sensor | `limited_by` | |  | |  | |  | always |
| `installer_max_current` | Installer maximum | sensor | `installer_max_ma` | A | ÷1000 | `current` | |  | | always |
| `boost` | Boost | binary sensor | `boost` | |  | |  | |  | always |
| `boost_time` | Boost time | sensor, number | `boost_left_s` | min | ÷60, rounded up | `duration` | | `boost_s` | 0 to 1440, step 5 | always |
| `session_limit_kind` | Session limit | sensor | `session_limit_kind` | |  | |  | |  | always |
| `session_limit_energy` | Session energy limit | sensor, number | `session_limit_wh` | kWh | ÷1000 | `energy` | | `session_limit_wh` | 0 to 200, step 1 | always |
| `session_limit_energy_used` | Session energy limit used | sensor | `session_limit_used_wh` | kWh | ÷1000 | `energy` | |  | | always |
| `session_limit_time` | Session time limit | sensor, number | `session_limit_s` | min | ÷60, rounded up | `duration` | | `session_limit_s` | 0 to 1440, step 5 | always |
| `session_limit_time_used` | Session time limit used | sensor | `session_limit_used_s` | min | ÷60, rounded up | `duration` | |  | | always |
| `session_limit_reached` | Session limit reached | binary sensor | `session_limit_reached` | |  | |  | |  | always |
| `solar_state` | Solar state | sensor | `solar_state` | |  | |  | |  | solar charging |
| `solar_reason` | Solar reason | sensor | `solar_reason` | |  | |  | |  | solar charging |
| `solar_hold_left` | Solar hold left | sensor | `solar_hold_left_s` | s | | `duration` | |  | | solar charging |
| `solar_current` | Solar current | sensor | `solar_current_ma` | A | ÷1000 | `current` | `measurement` | |  | solar charging |
| `solar_power` | Solar power for the car | sensor | `solar_power_w` | W | | `power` | `measurement` | |  | solar charging |
| `battery_power` | Battery power | sensor | `battery_power_w` | W | | `power` | `measurement` | |  | solar charging |
| `shedding_state` | Load shedding state | sensor | `shedding_state` | |  | |  | |  | load shedding |
| `shedding_reason` | Load shedding reason | sensor | `shedding_reason` | |  | |  | |  | load shedding |
| `shedding_current` | Load shedding current | sensor | `shedding_current_ma` | A | ÷1000 | `current` | `measurement` | |  | load shedding |
| `shedding_power_limit` | Load shedding power limit | sensor | `shedding_power_limit_w` | W | | `power` | |  | | load shedding |
| `grid_power` | Grid power | sensor | `grid_power_w` | W | | `power` | `measurement` | |  | solar charging or load shedding |
| `schedule_in_slot` | In a schedule slot | binary sensor | `schedule_in_slot` | |  | |  | |  | schedule |
| `schedule_goal_reached` | Schedule goal reached | binary sensor | `schedule_goal_reached` | |  | |  | |  | schedule |
| `schedule_goal` | Schedule goal | sensor | `schedule_goal_wh` | kWh | ÷1000 | `energy` | |  | | schedule |
| `schedule_next_change` | Next schedule change | sensor | `schedule_next_change_s` | s | | `duration` | |  | | schedule |
| `schedule_slots` | Schedule slots | sensor | `schedule_slots` | |  | |  | |  | schedule |
| `rfid` | Badge access | sensor | `rfid` | |  | |  | |  | badge required |
| `remote_start` | Start without badge allowed | binary sensor | `remote_start` | |  | |  | |  | badge required |
| `vehicle_soc` | Vehicle battery | sensor | `vehicle_soc_pct` | % | | `battery` | `measurement` | |  | state of charge source set |
| `vehicle_range` | Vehicle range | sensor | `vehicle_range` | km or mi | | `distance` | `measurement` | |  | range source set |
| `vehicle_charge_time_left` | Vehicle charge time left | sensor | `vehicle_charge_time_left_s` | s | | `duration` | |  | | charge time left source set |
| `vehicle_charge_limit` | Vehicle charge limit | sensor | `vehicle_charge_limit_pct` | % | |  | |  | | charge limit source set |
| `session_limit_soc` | Session battery limit | sensor, number | `session_limit_soc_pct` | % | |  | | `session_limit_soc_pct` | 0 to 100, step 1 | state of charge source set |
| `session_limit_range` | Session range limit | sensor, number | `session_limit_range` | km or mi | | `distance` | | `session_limit_range` | 0 to 1000, step 10 | range source set |
| `charge_enabled` | Charge enabled | binary sensor, switch | `charge_enabled` | |  | |  | `charge_enabled` | `ON`, `OFF` | always |
| `boost_until_unplugged` | Boost until unplugged | button | |  | |  | | `boost` | `PRESS` | always |
| `stop_boost` | Stop Boost | button | |  | |  | | `stop_boost` | `PRESS` | always |
| `clear_session_limit` | Clear session limit | button | |  | |  | | `clear_session_limit` | `PRESS` | always |
| `temporary_limit_command` | Temporary limit command | text | |  | |  | | `temporary_limit` | `0`, or mA, one space, s | always |
| `command_refused` | Command refused | event | `command_refused` | |  | |  | | `refused` | always |
