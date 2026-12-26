# Spec Delta

## MODIFIED Requirements

### Requirement: Session limit commands
`POST /api/v1/commands/session-limit` SHALL take exactly one of `duration_s`, `energy_wh`, `soc_pct`, `range_km` or `range_mi` and set the session limit. `POST /api/v1/commands/clear-session-limit` SHALL remove it, and SHALL succeed when there is none. Both SHALL need no installer session and SHALL answer 200 with the settings revision. A value out of range SHALL answer 422, `duration_out_of_range`, `energy_out_of_range`, `soc_out_of_range` or `range_out_of_range`, with its bounds.

#### Scenario: Ten kilowatt-hours
- **WHEN** a client posts {"energy_wh": 10000}
- **THEN** the response is 200 and the state shows a session limit of 10000 Wh with 0 Wh used

#### Scenario: Eighty percent
- **WHEN** a client posts {"soc_pct": 80} with the state of charge available
- **THEN** the response is 200 and the state shows a session limit of 80 %

#### Scenario: Both or neither
- **WHEN** a client posts {"duration_s": 7200, "energy_wh": 10000}, {"range_km": 200, "range_mi": 200}, or {}
- **THEN** the response is 400 with code "invalid_body" and the limit in force is unchanged

#### Scenario: Too much energy
- **WHEN** a client posts {"energy_wh": 250000}
- **THEN** the response is 422 with code "energy_out_of_range", min_wh 1000 and max_wh 200000

### Requirement: State reports the session limit
The state SHALL carry `session_limit`: `null`, or an object with `reached` and either `target_s` and `used_s`, `target_wh` and `used_wh`, `target_soc_pct`, `target_range_km` or `target_range_mi`. `used` SHALL never exceed the target. The gate SHALL be named `session_limit` wherever closed gates are listed.

#### Scenario: Half way
- **WHEN** a limit of 7200 s has 3600 s counted
- **THEN** the state holds {"target_s": 7200, "used_s": 3600, "reached": false}

#### Scenario: State of charge
- **WHEN** a limit of 80 % is in force and not reached
- **THEN** the state holds {"target_soc_pct": 80, "reached": false}

#### Scenario: Reached
- **WHEN** the limit is reached
- **THEN** `reached` is true, `paused_by` is `gate`, and the closed gates list `session_limit`

#### Scenario: Client that does not know it
- **WHEN** a client written before this change reads the state
- **THEN** every field it knew has the same name and meaning

## ADDED Requirements

### Requirement: A vehicle limit without its value is refused
A session limit by state of charge or range SHALL answer 409, `vehicle_value_unavailable`, while that value is not available in the unit of the request, except a reached limit asked again (`session-limits`).

#### Scenario: Value not available
- **WHEN** a client posts {"soc_pct": 80} and no state of charge is available
- **THEN** the response is 409 with code "vehicle_value_unavailable" and the limit in force is unchanged

### Requirement: State reports the vehicle values
The state SHALL carry `vehicle`: `null` without a vehicle topic, otherwise an object with a member per topic set, `soc_pct`, `range_km` or `range_mi`, `charge_time_left_s`, `charge_limit_pct`, each a whole number rounded down or `null` when not available. `soc_age_s` and `range_age_s` SHALL come with the first two, `null` when the value is retained or not available.

#### Scenario: Two topics
- **WHEN** the state of charge and range topics are set in km, `62.4` arrived 30 s ago and nothing arrived on the range
- **THEN** the state holds {"soc_pct": 62, "range_km": null, "soc_age_s": 30, "range_age_s": null}

#### Scenario: No topic
- **WHEN** no vehicle topic is set
- **THEN** `vehicle` is `null`

#### Scenario: Value lost
- **WHEN** the state of charge stops being available
- **THEN** every stream client receives, within 1000 ms, a state where `soc_pct` is `null`

### Requirement: Time alone sends no vehicle state
An age that grows and a remaining charge time that elapses SHALL cause no stream message by themselves. The end of the remaining time, or a message that moves its expected end, SHALL.

#### Scenario: Charge with a remaining time
- **WHEN** the remaining time is 3600 s, no message arrives for 60 s and nothing else changes
- **THEN** the stream carries no state because of the vehicle values, and the next state sent holds 3600 s less the time elapsed

### Requirement: Installer vehicle resource
With an installer session, `GET /api/v1/installer/vehicle` SHALL return the four topics (empty when not set), `range_unit` (`km` or `mi`), `mqtt_state`, `readings` as in `installer/measurements`, and in `refused` the topics that the broker refused in this session. `PUT` SHALL validate and store the topics and the unit in one write, apply them without a restart, and answer the resource as stored. Without an installer session both SHALL be refused.

#### Scenario: Topics stored
- **WHEN** an installer puts a state of charge topic and the unit `mi`
- **THEN** the response holds them, Nova subscribes to the topic within 10 s, and they survive a restart

#### Scenario: Unreadable value
- **WHEN** `unavailable` arrives on the state of charge topic and the installer reads the resource
- **THEN** its reading holds the error `not_a_number` and its age

#### Scenario: Without a session
- **WHEN** a client without an installer session reads or stores the resource
- **THEN** it is refused, no topic is shown and nothing is stored

#### Scenario: Topic not valid
- **WHEN** an installer puts `car/#` as the range topic
- **THEN** the response is 422 `invalid_field` naming `range_topic`, and nothing is stored

#### Scenario: Refused by the broker
- **WHEN** the broker refuses the range topic
- **THEN** `refused` holds `range_topic` until the session ends, and `mqtt_state` is `connected`

#### Scenario: Too early or busy
- **WHEN** an installer puts topics before the running image is marked valid, or while an MQTT or vehicle store is under way
- **THEN** the response is 409 `image_not_confirmed`, or 503 `busy`, and nothing is stored

#### Scenario: Write failed
- **WHEN** the write fails
- **THEN** the response is 503 `storage_error`, and the topics and values in force are unchanged
