# Spec Delta

## ADDED Requirements

### Requirement: Session limit commands
`POST /api/v1/commands/session-limit` SHALL take exactly one of `duration_s` or `energy_wh` and set the session limit. `POST /api/v1/commands/clear-session-limit` SHALL remove it, and SHALL succeed when there is none. Both SHALL need no installer session and SHALL answer 200 with the settings revision. A value out of range SHALL answer 422, `duration_out_of_range` or `energy_out_of_range`, with its bounds.

#### Scenario: Ten kilowatt-hours
- **WHEN** a client posts {"energy_wh": 10000}
- **THEN** the response is 200 and the state shows a session limit of 10000 Wh with 0 Wh used

#### Scenario: Both or neither
- **WHEN** a client posts {"duration_s": 7200, "energy_wh": 10000}, or {}
- **THEN** the response is 400 with code "invalid_body" and the limit in force is unchanged

#### Scenario: Too much energy
- **WHEN** a client posts {"energy_wh": 250000}
- **THEN** the response is 422 with code "energy_out_of_range", min_wh 1000 and max_wh 200000

### Requirement: State reports the session limit
The state SHALL carry `session_limit`: `null`, or an object with `reached` and either `target_s` and `used_s` or `target_wh` and `used_wh`. `used` SHALL never exceed the target. The gate SHALL be named `session_limit` wherever closed gates are listed.

#### Scenario: Half way
- **WHEN** a limit of 7200 s has 3600 s counted
- **THEN** the state holds {"target_s": 7200, "used_s": 3600, "reached": false}

#### Scenario: Reached
- **WHEN** the limit is reached
- **THEN** `reached` is true, `paused_by` is `gate`, and the closed gates list `session_limit`

#### Scenario: Client that does not know it
- **WHEN** a client written before this change reads the state
- **THEN** every field it knew has the same name and meaning

## MODIFIED Requirements

### Requirement: Commands map one-to-one to charger commands
Each command endpoint SHALL submit exactly one charger command (mode, permanent limit, temporary limit, clear temporary limit, session limit, clear session limit, pause, resume) and SHALL return 200 with the settings revision when accepted. Handlers SHALL NOT apply limits, gates or timing rules themselves.

#### Scenario: User lowers the limit during a charge
- **WHEN** a client posts {"limit_ma": 10000} to /api/v1/commands/permanent-limit while charging at 16000 mA
- **THEN** the response is 200 with the new settings_rev and the next control frame sets 10 A

#### Scenario: Mode Off
- **WHEN** a client posts {"mode": "off"} to /api/v1/commands/mode
- **THEN** the response is 200 and the state reports mode "off" and status paused by "mode_off" once the controller confirms
