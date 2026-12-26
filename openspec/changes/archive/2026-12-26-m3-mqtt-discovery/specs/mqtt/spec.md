# Spec Delta

## RENAMED Requirements

- FROM: `### Requirement: Nova publishes a minimal state at a bounded rate`
- TO: `### Requirement: Nova publishes its state at a bounded rate`
- FROM: `### Requirement: MQTT never acts on the charger`
- TO: `### Requirement: Measurement messages never act on the charger`

## MODIFIED Requirements

### Requirement: Nova publishes its state at a bounded rate
While connected, Nova SHALL publish each value of its state on its own topic under `<base>/`, with a raw payload at QoS 0: `status` retained, every other topic not retained. A topic SHALL be published when its value changes, at most once per 5000 ms, and again 60000 ms after its last publication. An accepted command SHALL free the topics of the settings from the 5000 ms once. A value that becomes null or stale SHALL be published as `None`. Publication SHALL write nothing to flash.

#### Scenario: Fast-changing current
- **WHEN** the measured current changes every second for 60 s
- **THEN** `current_ma` is published at most 12 times in that minute

#### Scenario: Two limits in a row
- **WHEN** a command changes the current limit 2 s after another one
- **THEN** `current_limit_ma` publishes the second value within 2000 ms of its command

#### Scenario: Stale snapshot
- **WHEN** the state's status is `unknown` because the snapshot is stale
- **THEN** `status` publishes `unknown` and the topics of the measurements publish `None`

#### Scenario: Value known again
- **WHEN** the current was published as `None` and a fresh reading gives 16000 mA
- **THEN** `current_ma` publishes `16000`

### Requirement: Measurement messages never act on the charger
Messages received on a measurement topic SHALL only update the readings and the MQTT status, never queue a command or change a cap, a gate, a mode or a setting. The MQTT client SHALL NOT send RAPI frames. The only commands it hands to the charger SHALL be those of `mqtt-control`. Only the control turn SHALL act on the readings, by the rules of `grid-measurement`, `rapi-link`, `load-shedding` and `solar-divert`.

#### Scenario: Message on a measurement topic during a charge
- **WHEN** load shedding is disabled, a charge runs in mode Normal and measurement messages arrive on topics other than the voltage
- **THEN** the RAPI frames sent are those of the polling and control schedule alone, and the charge current is unchanged

### Requirement: Each quantity keeps only its latest reading, in RAM
For each quantity Nova SHALL keep only the latest reading in RAM, with its value or its error, its monotonic receive time and whether a retained message stored it, readable from either core. An error SHALL replace the earlier value. A reading's receive time SHALL never be earlier than the previous one's. Nothing received on a measurement topic SHALL be written to flash.

#### Scenario: Error after a value
- **WHEN** `12` and then `unknown` arrive on the L1 topic
- **THEN** the L1 reading is the error `not_a_number`, and 12000 is no longer reported as the latest

#### Scenario: Restart
- **WHEN** Nova restarts
- **THEN** every reading is empty until a new message arrives

#### Scenario: Ten minutes of readings
- **WHEN** every measurement topic receives one message per second for 10 minutes
- **THEN** no record store runs and the `nvs` erase count is unchanged

### Requirement: Availability uses a retained last will
Nova SHALL connect with a last will of `offline` on `<base>/availability`, retained. It SHALL publish `online` there, retained, once the values of its state are published in the session, and at most 10 s after its subscriptions. A settings change SHALL end the session with a normal disconnect, without the will, after publishing `offline` there, retained, on the base topic of the session that ends; a factory reset SHALL do the same when a session is up, on a best effort within one second.

#### Scenario: Nova loses power
- **WHEN** Nova loses power while connected
- **THEN** the broker publishes `offline` on `<base>/availability` within 60 s

#### Scenario: Disabled while connected
- **WHEN** MQTT is disabled, or the broker or base topic changes, while connected
- **THEN** `offline` is published, retained, on `<old base>/availability` within one second, the session ends with a normal disconnect, and no will is sent

#### Scenario: Connected
- **WHEN** Nova connects
- **THEN** `<base>/availability` holds `online`, retained

#### Scenario: State changed during a cut
- **WHEN** the charge is paused, the session is lost, the charge resumes, and Nova connects again
- **THEN** `status` publishes `charging` before `availability` publishes `online`

#### Scenario: Slow broker
- **WHEN** the values are not all out 10 s after the subscriptions
- **THEN** `online` is the next message, right after the one being sent at that time

## ADDED Requirements

### Requirement: Topics of the charge
Nova SHALL publish `status`, `pause_reason`, `resume_in_s`, `vehicle_connected`, `closed_gates`, `fault_code`, `link`, `warnings`, `current_ma`, `power_w`, `voltage_mv`, `temperature_ddegc`, `session_wh`, `session_charge_time_s`, `total_wh` and `wifi_rssi_dbm`, with the values and codes of the HTTP state document.

#### Scenario: Paused by the user
- **WHEN** the user pauses the charge
- **THEN** `status` publishes `paused` and `pause_reason` publishes `user_pause`

#### Scenario: Charging
- **WHEN** a charge runs and nothing pauses it
- **THEN** `pause_reason` and `closed_gates` publish `none`

### Requirement: The charge enabled state
Nova SHALL publish `charge_enabled`: `OFF` while only a resume, or leaving mode Off, lets the car charge (mode Off, a user pause, an external stop, a reached session limit), `ON` otherwise, also while Nova waits by itself (closed gate, minimum off time, schedule, sun), and `None` while `status` is `unknown`. While `status` is `fault` or `disabled` there is no pause reason: a user pause or an external stop then reads `ON` until the status says it again.

#### Scenario: User pause reads off
- **WHEN** the user paused the charge, with or without a car connected, also while a gate is closed or the minimum off time runs
- **THEN** once the controller sleeps, `charge_enabled` publishes `OFF`

#### Scenario: Stopped by something else
- **WHEN** mode Off is set, the controller was stopped by something else, or the session limit is reached
- **THEN** `charge_enabled` publishes `OFF`

#### Scenario: Nova waits by itself
- **WHEN** nothing but a closed gate, the minimum off time, the schedule or the sun keeps the car from charging
- **THEN** `charge_enabled` publishes `ON`

#### Scenario: Controller unknown
- **WHEN** `status` is `unknown`
- **THEN** `charge_enabled` publishes `None`

### Requirement: Topics of the limits and modes
Nova SHALL publish `mode`, `current_limit_ma`, `temporary_limit_ma`, `temporary_limit_left_s`, `permitted_ma`, `limited_by`, `installer_max_ma`, `boost`, `boost_left_s`, `session_limit_kind`, `session_limit_wh`, `session_limit_used_wh`, `session_limit_s`, `session_limit_used_s` and `session_limit_reached`. A limit or a Boost that is not in force SHALL read `0`, and the kind `none`.

#### Scenario: Boost until unplugged
- **WHEN** a Boost without a time runs
- **THEN** `boost` publishes `ON` and `boost_left_s` publishes `None`

#### Scenario: Time limit
- **WHEN** a session limit of 7200 s has 1800 s counted
- **THEN** `session_limit_kind` is `time`, `session_limit_s` 7200, `session_limit_used_s` 1800, and `session_limit_wh` 0

### Requirement: Topics of the options
Nova SHALL publish `solar_state`, `solar_reason`, `solar_hold_left_s`, `solar_current_ma`, `solar_power_w` and `battery_power_w` only while solar charging is on; `shedding_state`, `shedding_reason`, `shedding_current_ma` and `shedding_power_limit_w` only while load shedding is on; `grid_power_w` while either is on; and `schedule_in_slot`, `schedule_goal_reached`, `schedule_goal_wh`, `schedule_next_change_s` and `schedule_slots` only while the schedule is on.

#### Scenario: Options off
- **WHEN** the three options are off
- **THEN** none of these topics is published

#### Scenario: Next slot
- **WHEN** the schedule is on, no slot runs, and the next one starts in 2 h
- **THEN** `schedule_in_slot` publishes `OFF` and `schedule_next_change_s` publishes `7200`

### Requirement: The schedule slots are published as one line
`schedule_slots` SHALL hold the stored slots in their order, separated by commas, or `none`. A slot SHALL be the days it starts, as digits from 1 (Monday) to 7 (Sunday), one space, then its local start and end as `HH:MM-HH:MM`. As in the HTTP API, an end that is not after the start is on the next day.

#### Scenario: Nights and week-end
- **WHEN** the schedule holds Monday to Friday from 22:00 to 06:00, and Saturday and Sunday from 00:00 to 00:00
- **THEN** `schedule_slots` publishes `12345 22:00-06:00,67 00:00-00:00`

### Requirement: Payload formats of the state
Numbers SHALL be decimal integers in the unit that the topic name ends with, true or false values `ON` or `OFF`, and codes those of the HTTP API. `closed_gates` and `warnings` SHALL be codes separated by commas, or `none`, of at most 255 bytes; codes that do not fit SHALL be replaced by a final `more`.

#### Scenario: Two gates closed
- **WHEN** the mode is Off and the heartbeat is lost
- **THEN** `closed_gates` publishes `mode_off,heartbeat_unavailable`

#### Scenario: Every warning at once
- **WHEN** every warning is active
- **THEN** `warnings` is at most 255 bytes, holds whole codes only and ends with `more`

### Requirement: Durations do not flood the broker
A remaining time SHALL be published when it starts, when it ends, when it changes by more than 5 s other than by elapsing, and every 60000 ms. It SHALL read `0` while nothing runs. A charging time SHALL be published at most once per 60000 ms, and when the charge starts or stops.

#### Scenario: Boost of one hour
- **WHEN** a Boost of 3600 s runs to its end
- **THEN** `boost_left_s` is published at most 62 times, the first with 3600 and the last with 0

#### Scenario: Charging time
- **WHEN** a charge runs for 600 s without a change of status
- **THEN** `session_charge_time_s` is published at most 11 times

### Requirement: A refused optional subscription keeps the session
Nova SHALL subscribe to the measurement topics first. When the broker refuses the command topic or `homeassistant/status`, or does not answer within 10 s, Nova SHALL keep the session, record the last error `refused`, and go on reading measurements and publishing. It SHALL ask again only in the next session.

#### Scenario: Command topic refused
- **WHEN** commands are accepted in the settings, load shedding is on, and the broker refuses the command topic
- **THEN** the session stays connected, load shedding keeps its inputs live, the values are published, and the MQTT status tells that commands are refused

#### Scenario: Start topic refused
- **WHEN** the broker refuses `homeassistant/status`
- **THEN** the session stays connected and the announcements are published
