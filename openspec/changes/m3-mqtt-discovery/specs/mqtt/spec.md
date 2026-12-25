# Spec Delta

## RENAMED Requirements

- FROM: `### Requirement: Nova publishes a minimal state at a bounded rate`
- TO: `### Requirement: Nova publishes its state at a bounded rate`
- FROM: `### Requirement: MQTT never acts on the charger`
- TO: `### Requirement: Measurement messages never act on the charger`

## MODIFIED Requirements

### Requirement: Nova publishes its state at a bounded rate
While connected, Nova SHALL publish each value of its state on its own topic under `<base>/`, with a raw payload at QoS 0: `status` retained, every other topic not retained. A topic SHALL be published when its value changes, at most once per 5000 ms, and again 60000 ms after its last publication. A value that becomes null or stale SHALL be published as `None`. Publication SHALL write nothing to flash.

#### Scenario: Fast-changing current
- **WHEN** the measured current changes every second for 60 s
- **THEN** `current_ma` is published at most 12 times in that minute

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

## ADDED Requirements

### Requirement: Topics of the charge
Nova SHALL publish `status`, `pause_reason`, `resume_in_s`, `vehicle_connected`, `closed_gates`, `fault_code`, `link`, `warnings`, `current_ma`, `power_w`, `voltage_mv`, `temperature_ddegc`, `session_wh`, `session_charge_time_s`, `total_wh` and `wifi_rssi_dbm`, with the values and codes of the HTTP state document.

#### Scenario: Paused by the user
- **WHEN** the user pauses the charge
- **THEN** `status` publishes `paused` and `pause_reason` publishes `user_pause`

#### Scenario: Charging
- **WHEN** a charge runs and nothing pauses it
- **THEN** `pause_reason` and `closed_gates` publish `none`

### Requirement: Topics of the limits and modes
Nova SHALL publish `mode`, `current_limit_ma`, `temporary_limit_ma`, `temporary_limit_left_s`, `permitted_ma`, `limited_by`, `installer_max_ma`, `boost`, `boost_left_s`, `session_limit_kind`, `session_limit_wh`, `session_limit_used_wh`, `session_limit_s`, `session_limit_used_s` and `session_limit_reached`. A limit or a Boost that is not in force SHALL read `0`, and the kind `none`.

#### Scenario: Boost until unplugged
- **WHEN** a Boost without a time runs
- **THEN** `boost` publishes `ON` and `boost_left_s` publishes `None`

#### Scenario: Time limit
- **WHEN** a session limit of 7200 s has 1800 s counted
- **THEN** `session_limit_kind` is `time`, `session_limit_s` 7200, `session_limit_used_s` 1800, and `session_limit_wh` 0

### Requirement: Topics of the options
Nova SHALL publish `solar_state`, `solar_reason`, `solar_current_ma`, `solar_power_w` and `battery_power_w` only while solar charging is on; `shedding_state`, `shedding_reason`, `shedding_current_ma` and `shedding_power_limit_w` only while load shedding is on; `grid_power_w` while either is on; and `schedule_in_slot`, `schedule_goal_reached` and `schedule_next_change_s` only while the schedule is on.

#### Scenario: Options off
- **WHEN** the three options are off
- **THEN** none of these topics is published

#### Scenario: Next slot
- **WHEN** the schedule is on, no slot runs, and the next one starts in 2 h
- **THEN** `schedule_in_slot` publishes `OFF` and `schedule_next_change_s` publishes `7200`

### Requirement: Payload formats of the state
Numbers SHALL be decimal integers in the unit that the topic name ends with, true or false values `ON` or `OFF`, and codes those of the HTTP API. `closed_gates` and `warnings` SHALL be codes separated by commas, or `none`, of at most 255 bytes; codes that do not fit SHALL be replaced by a final `more`.

#### Scenario: Two gates closed
- **WHEN** the mode is Off and the heartbeat is lost
- **THEN** `closed_gates` publishes `mode_off,heartbeat_unavailable`

#### Scenario: Every warning at once
- **WHEN** every warning is active
- **THEN** `warnings` is at most 255 bytes, holds whole codes only and ends with `more`

### Requirement: Durations do not flood the broker
A remaining time SHALL be published when it starts, when it ends, when it changes by more than 5 s other than by elapsing, and every 60000 ms. A charging time SHALL be published at most once per 60000 ms, and when the charge starts or stops.

#### Scenario: Boost of one hour
- **WHEN** a Boost of 3600 s runs to its end
- **THEN** `boost_left_s` is published at most 62 times, the first with 3600 and the last with 0

#### Scenario: Charging time
- **WHEN** a charge runs for 600 s without a change of status
- **THEN** `session_charge_time_s` is published at most 11 times
