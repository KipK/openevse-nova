# Spec Delta

## MODIFIED Requirements

### Requirement: Each command has its own topic under the base topic
With the option on, Nova SHALL accept on `<base>/set/`: `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct` and `session_limit_range` with a value, `charge_enabled` with `ON`, which resumes, or `OFF`, which pauses, and `boost`, `stop_boost` and `clear_session_limit` with the payload `PRESS`. No other user or installer action SHALL be reachable over MQTT.

#### Scenario: Pause and resume
- **WHEN** a charge runs, `OFF` is published on `<base>/set/charge_enabled`, and 60 s later `ON`
- **THEN** the charge pauses as after a pause on the web page, then resumes as after a resume

#### Scenario: Mode
- **WHEN** `off` is published on `<base>/set/mode`
- **THEN** mode Off is set as by the web page

#### Scenario: Current limit
- **WHEN** `10000` is published on `<base>/set/current_limit_ma`
- **THEN** the permanent limit is 10000 mA

#### Scenario: Boost for a time
- **WHEN** `7200` is published on `<base>/set/boost_s` in mode Solar
- **THEN** a Boost of 7200 s runs

#### Scenario: Boost until unplugged
- **WHEN** `PRESS` is published on `<base>/set/boost` in mode Scheduled
- **THEN** a Boost runs until the vehicle is unplugged

#### Scenario: Unknown command
- **WHEN** a message arrives on `<base>/set/installer_max_ma`
- **THEN** nothing changes and it is counted as an unknown topic

### Requirement: Zero removes the limit or the Boost of its topic
`0` on `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct` or `session_limit_range` SHALL remove a session limit of that kind, whatever its unit, and leave one of another kind in force. `0` on `boost_s` SHALL stop a Boost. `0` on `temporary_limit` SHALL remove the temporary limit. With nothing to remove, `0` SHALL be accepted and change nothing.

#### Scenario: Same limit again
- **WHEN** a session limit of 10000 Wh has 4000 Wh counted and `10000` is published on `<base>/set/session_limit_wh`
- **THEN** the limit is 10000 Wh and its count starts again, as over HTTP

#### Scenario: Limit of the other kind
- **WHEN** a session limit of 10000 Wh is in force and `0` is published on `<base>/set/session_limit_s`
- **THEN** the limit of 10000 Wh stays in force

#### Scenario: Boost stopped
- **WHEN** a Boost runs and `0` is published on `<base>/set/boost_s`
- **THEN** the Boost ends and the mode decides again

## ADDED Requirements

### Requirement: Vehicle limits can be set over MQTT
With "accept commands" on, a number on `<base>/set/session_limit_soc_pct` SHALL set a limit in %, and one on `<base>/set/session_limit_range` a limit in the unit chosen for the range. Each SHALL be refused as `vehicle_value_unavailable` while its value is not available, except a reached limit asked again.

#### Scenario: Eighty percent
- **WHEN** the state of charge is available and `80` is published on `<base>/set/session_limit_soc_pct`
- **THEN** the session limit is 80 %

#### Scenario: Range in miles
- **WHEN** the unit is miles, the range is available and `200` is published on `<base>/set/session_limit_range`
- **THEN** the session limit is 200 mi

#### Scenario: Car silent
- **WHEN** the state of charge is not available and `80` is published on `<base>/set/session_limit_soc_pct`
- **THEN** `command_refused` carries `session_limit_soc_pct` and `vehicle_value_unavailable`, and the limit in force is unchanged

#### Scenario: Automation that repeats the limit
- **WHEN** a limit of 80 % is reached and `80` is published again on `<base>/set/session_limit_soc_pct`, the state of charge being available or not
- **THEN** nothing is refused, the limit stays reached and the charge stays paused

#### Scenario: Removed without a value
- **WHEN** a limit of 80 % is in force, the state of charge is not available, and `0` is published on `<base>/set/session_limit_soc_pct`
- **THEN** no limit is in force
