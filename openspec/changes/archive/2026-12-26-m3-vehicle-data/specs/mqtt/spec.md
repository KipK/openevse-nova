# Spec Delta

## MODIFIED Requirements

### Requirement: Payload formats of the state
Numbers SHALL be decimal integers in the unit that the topic name ends with, or for `vehicle_range` and `session_limit_range` in the unit chosen for the range, true or false values `ON` or `OFF`, and codes those of the HTTP API. `closed_gates` and `warnings` SHALL be codes separated by commas, or `none`, of at most 255 bytes; codes that do not fit SHALL be replaced by a final `more`.

#### Scenario: Two gates closed
- **WHEN** the mode is Off and the heartbeat is lost
- **THEN** `closed_gates` publishes `mode_off,heartbeat_unavailable`

#### Scenario: Every warning at once
- **WHEN** every warning is active
- **THEN** `warnings` is at most 255 bytes, holds whole codes only and ends with `more`

### Requirement: A refused optional subscription keeps the session
Nova SHALL subscribe to the measurement topics first. When the broker refuses the command topic, `homeassistant/status` or a vehicle topic, or does not answer within 10 s, Nova SHALL keep the session, record the last error `refused`, and go on reading measurements and publishing. It SHALL ask again only in the next session.

#### Scenario: Command topic refused
- **WHEN** commands are accepted in the settings, load shedding is on, and the broker refuses the command topic
- **THEN** the session stays connected, load shedding keeps its inputs live, the values are published, and the MQTT status tells that commands are refused

#### Scenario: Start topic refused
- **WHEN** the broker refuses `homeassistant/status`
- **THEN** the session stays connected and the announcements are published

#### Scenario: Vehicle topic refused
- **WHEN** load shedding is on, four vehicle topics are set, and the broker refuses one or does not answer for it
- **THEN** the session stays connected, load shedding keeps its inputs live, the other vehicle topics are read, and `installer/vehicle` names the one refused

### Requirement: Measurement messages never act on the charger
Messages received on a measurement or vehicle topic SHALL only update the readings and the MQTT status, never queue a command or change a cap, a gate, a mode or a setting. The MQTT client SHALL NOT send RAPI frames. The only commands it hands to the charger SHALL be those of `mqtt-control`. Only the control turn SHALL act on the readings, by the rules of `grid-measurement`, `rapi-link`, `load-shedding`, `solar-divert`, and for the vehicle topics `session-limits`.

#### Scenario: Message on a measurement topic during a charge
- **WHEN** load shedding is disabled, a charge runs in mode Normal and measurement messages arrive on topics other than the voltage
- **THEN** the RAPI frames sent are those of the polling and control schedule alone, and the charge current is unchanged

#### Scenario: Message on a vehicle topic
- **WHEN** a charge runs without a limit by state of charge or range, and messages arrive on every vehicle topic
- **THEN** the RAPI frames sent and the charge current are unchanged

### Requirement: Retained replays are dropped unless the installer allows them
With "use retained values" off, a measurement message delivered with the retain flag SHALL be dropped and counted, and SHALL NOT change the reading. With it on, it SHALL update the reading, marked retained; only a live message SHALL clear the mark. In a session, a retained message SHALL NOT replace a reading stored by a live message of that session. A retained message on the dynamic power limit topic SHALL update its reading, marked retained, whatever the option; so SHALL one on a vehicle topic.

#### Scenario: Retained value at subscription
- **WHEN** "use retained values" is off, the grid power topic holds a retained `5000` and Nova subscribes
- **THEN** the grid power reading stays empty, and the dropped-retained count is 1

#### Scenario: Live value after a retained one
- **WHEN** "use retained values" is off and a live `4200` follows the retained `5000`
- **THEN** the grid power reading is 4200000, not marked retained

#### Scenario: Retained value allowed
- **WHEN** "use retained values" is on, the grid power topic holds a retained `5000` and Nova subscribes
- **THEN** the grid power reading is 5000000, marked retained, and the dropped-retained count is unchanged

#### Scenario: Live value clears the mark
- **WHEN** "use retained values" is on and a live `4200` follows the retained `5000`
- **THEN** the grid power reading is 4200000, not marked retained

#### Scenario: Retained after a live value in the same session
- **WHEN** "use retained values" is on and a retained message arrives after a live `4200` of the same session
- **THEN** the reading stays 4200000, not marked retained, and the dropped-retained count grows by 1

#### Scenario: Option turned on
- **WHEN** the grid power reading is a live 4200000 and the installer stores "use retained values" on
- **THEN** the reading is empty at once, and the broker's retained value replayed to the new session is stored marked retained, never as live

#### Scenario: Retained dynamic power limit with the option off
- **WHEN** "use retained values" is off and the dynamic power limit topic holds a retained `4000` when Nova subscribes
- **THEN** the dynamic power limit reading is 4000000, marked retained, and the dropped-retained count is unchanged

#### Scenario: Retained vehicle value with the option off
- **WHEN** "use retained values" is off and the state of charge topic holds a retained `62` when Nova subscribes
- **THEN** its reading is 62000, marked retained, and the dropped-retained count is unchanged

## ADDED Requirements

### Requirement: Topics of the vehicle
Nova SHALL publish `vehicle_soc_pct` and `session_limit_soc_pct` only while the state of charge topic is set, `vehicle_range` and `session_limit_range` only while the range topic is, `vehicle_charge_time_left_s` and `vehicle_charge_limit_pct` only while theirs is. A value not available SHALL be `None`, and a limit of another kind or none `0`. `session_limit_range` SHALL be `None` while a limit in the other unit is in force. `session_limit_kind` SHALL be `soc` or `range` for these limits.

#### Scenario: Limit at eighty percent
- **WHEN** a limit of 80 % is in force and the state of charge is 62.4 %
- **THEN** `session_limit_kind` is `soc`, `session_limit_soc_pct` 80, `vehicle_soc_pct` 62, `session_limit_wh` 0

#### Scenario: Car silent
- **WHEN** the state of charge has not arrived for 86401 s
- **THEN** `vehicle_soc_pct` publishes `None`

#### Scenario: Nothing set
- **WHEN** no vehicle topic is set
- **THEN** none of these topics is published
