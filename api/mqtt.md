# Nova MQTT contract

What Nova publishes over MQTT, for people who write a card or an automation. It goes with
[`openapi.yaml`](openapi.yaml): the values and codes are those of the state document of the HTTP
API (`GET /api/v1/state`), and the lists of codes are the schemas of that file.

`<base>` is the base topic of the MQTT settings.

## Topics

Each value has its own topic under `<base>/`. The payload is raw text, never JSON.

### Publication

- QoS 0. Only `status` is retained.
- A topic is published when its value changes, at most once every 5 seconds, and again 60 seconds
  after its last publication. After an accepted command, the topics marked "Setting" do not wait
  for those 5 seconds, once.
- A value that is unknown or too old is `None`.
- A **remaining time** (column "Update") is published when it starts, when it ends, when its
  expected end moves by more than 5 seconds, and every 60 seconds. It is `0` while nothing runs.
  Do not expect one message per second: count down yourself.
- A **charging time** is published once every 60 seconds, when the charge starts or stops, and when
  its count goes down.
- A topic of an option is published only while that option is on (column "Published while").
- When Nova connects, `status` is the first of the values.

### Formats

- Numbers are decimal integers in the unit of the "Unit" column. A negative number starts with `-`.
- True or false values are `ON` or `OFF`.
- A list is codes separated by commas, or `none`. It is at most 255 bytes: codes that do not fit
  are replaced by a final `more`.
- Schedule slots are one line, the stored slots in their order, separated by commas. A slot is the
  days it starts, as digits from 1 (Monday) to 7 (Sunday), one space, then its local start and end
  as `HH:MM-HH:MM`. An end that is not after the start is on the next day. Example:
  `12345 22:00-06:00,67 00:00-00:00`. Without any slot: `none`.

While `status` is `unknown`, `pause_reason`, `resume_in_s`, `vehicle_connected`, `current_ma`,
`power_w` and `temperature_ddegc` are `None`. So are `voltage_mv`, `grid_power_w`,
`solar_power_w` and `battery_power_w` when Nova's charger data is out of date. The settings, the
energy and the times counted keep their value.

### List

| Topic | Unit | Values | Published while | Update | Setting |
|---|---|---|---|---|---|
| `status` | | code: `components.schemas.Status`, `kind` | always | value | |
| `pause_reason` | | code: `components.schemas.Status`, `paused_by`; `none` when not paused | always | value | |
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
| `permitted_ma` | mA | current permitted now | always | value | |
| `limited_by` | | code: `components.schemas.CapSource` | always | value | |
| `installer_max_ma` | mA | installer maximum; `0` before commissioning | always | value | |
| `boost` | | `ON`, `OFF` | always | value | yes |
| `boost_left_s` | s | `0`: no Boost; `None`: until the vehicle is unplugged | always | remaining time | yes |
| `session_limit_kind` | | `energy`, `time` or `none` | always | value | yes |
| `session_limit_wh` | Wh | energy limit of the session; `0`: none | always | value | yes |
| `session_limit_used_wh` | Wh | counted towards that limit | always | value | |
| `session_limit_s` | s | time limit of the session; `0`: none | always | value | yes |
| `session_limit_used_s` | s | counted towards that limit | always | charging time | |
| `session_limit_reached` | | `ON`, `OFF` | always | value | |
| `solar_state` | | code: `components.schemas.Solar`, `state` | solar charging | value | |
| `solar_reason` | | code: `components.schemas.Solar`, `reason`; `none` | solar charging | value | |
| `solar_hold_left_s` | s | time left of the hold | solar charging | remaining time | |
| `solar_current_ma` | mA | current the sun allows; `None` while the sun does not decide | solar charging | value | |
| `solar_power_w` | W | solar power for the car | solar charging | value | |
| `battery_power_w` | W | positive: the battery supplies the house | solar charging | value | |
| `shedding_state` | | code: `components.schemas.Shedding`, `state` | load shedding | value | |
| `shedding_reason` | | code: `components.schemas.Shedding`, `reason`; `none` | load shedding | value | |
| `shedding_current_ma` | mA | current that load shedding allows | load shedding | value | |
| `shedding_power_limit_w` | W | power limit in force; `None`: none set | load shedding | value | |
| `grid_power_w` | W | positive: import from the grid | solar charging or load shedding | value | |
| `schedule_in_slot` | | `ON`, `OFF`; `None` while the time is unknown | schedule | value | |
| `schedule_goal_reached` | | `ON`, `OFF` | schedule | value | |
| `schedule_goal_wh` | Wh | energy goal; `0`: none | schedule | value | |
| `schedule_next_change_s` | s | time until a slot starts or ends, to the minute, as wall-clock time: a change to or from daylight saving time in between is not counted; `None`: no change to come, or the time is unknown | schedule | remaining time | |
| `schedule_slots` | | schedule slots, see "Formats" | schedule | value | |
