# Nova MQTT contract

What Nova publishes over MQTT and the commands it accepts, for people who write a card or an
automation. It goes with [`openapi.yaml`](openapi.yaml): the values and codes are those of the state
document of the HTTP API (`GET /api/v1/state`), and the lists of codes are the schemas of that file.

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

## Commands

Nova accepts commands only while the installer option "accept commands" is on. It then subscribes to
`<base>/set/+`. A command does what the same request of the HTTP API does, with the same limits and
the same refusals: `POST /api/v1/commands/...` of `openapi.yaml`.

### Sending

- One raw value per topic, never JSON: decimal digits for a number, `PRESS` for an action. Spaces and
  line ends around it are ignored. A payload has at most 32 bytes, with them.
- Never set the retain flag. Nova drops a retained command, whatever the option "use retained
  values". With MQTT 3.1.1, a broker sends the flag only at the subscription: a command retained while
  Nova is connected acts, and a bridge between two brokers can deliver an old one as new when it
  reconnects.
- Use QoS 0. Nova keeps no command for later: one sent while it is away, or while its MQTT settings
  are saved, is lost without a refusal.
- Commands apply in the order received. In any second, Nova applies at most 4 stops (`pause`, and
  `off` on `mode`) and at most 4 other commands. The others are refused as `busy`.
- To know whether a command was applied, look at the state topics, not at the command.
- A session limit sent again starts its count again, even with the same value.

### List

| Topic under `<base>/set/` | Payload | Same as `commands/...` | `0` |
|---|---|---|---|
| `mode` | code: `components.schemas.Mode` | `mode` | |
| `current_limit_ma` | number, mA | `permanent-limit` | |
| `temporary_limit` | number, mA, one space, number, s | `temporary-limit` | clears the temporary limit |
| `boost_s` | number, s | `boost` | stops the Boost |
| `session_limit_wh` | number, Wh | `session-limit` | clears a limit in energy, not one in time |
| `session_limit_s` | number, s | `session-limit` | clears a limit in time, not one in energy |
| `pause` | `PRESS` | `pause` | |
| `resume` | `PRESS` | `resume` | |
| `boost` | `PRESS`: until the vehicle is unplugged | `boost` | |
| `stop_boost` | `PRESS` | `stop-boost` | |
| `clear_session_limit` | `PRESS` | `clear-session-limit` | |

Example: `8000 7200` on `<base>/set/temporary_limit` allows 8 A for two hours. A `0` with nothing to
remove is accepted and changes nothing.

### Refusals

A refused command changes nothing, and Nova publishes why on `<base>/command_refused`, QoS 0, not
retained:

```json
{"event_type":"refused","command":"resume","reason":"too_soon","retry_after_s":20}
```

- `command` is the topic under `<base>/set/`.
- `reason` is `invalid_payload`, or the `code` of the HTTP error (`components.schemas.Error`).
  `outcome_unknown` means that the charger did not answer in time: the command will not be applied
  later.
- After `busy` or `outcome_unknown` on a stop (`pause`, or `off` on `mode`), look at `status`, and send
  the stop again if the charge goes on.
- The other members are those of the HTTP error: `min_ma` and `max_ma`, `min_s` and `max_s`, `min_wh`
  and `max_wh`, `retry_after_s`, `gates`.
- In any second, at most one refusal of a stop and one of another command are published: the latest.
- An unknown name under `<base>/set/` and a retained command are ignored without a refusal.
