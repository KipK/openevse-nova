# Spec Delta

## ADDED Requirements

### Requirement: Schedule resource
`GET` and `PUT /api/v1/schedule` SHALL read and store the whole schedule: `enabled`, `slots` (each `days`, a bit per day with Monday as 1, `start_minute`, `end_minute`), `sun_outside`, `goal_wh` or null, and `time_zone` or null. Both SHALL need no installer session. A `PUT` SHALL apply at once and answer 200 with what is stored; an invalid field SHALL answer 422 `invalid_field` with its name, and change nothing.

#### Scenario: Two slots
- **WHEN** a client puts two slots, a goal of 15000 Wh and the zone of Paris
- **THEN** the response is 200, `GET` returns the same document, and `schedule.rev` in the state has increased

#### Scenario: Seventh slot
- **WHEN** a client puts 7 slots
- **THEN** the response is 422 with field "slots" and the schedule is unchanged

#### Scenario: On without a time zone
- **WHEN** a client puts `enabled` true with `time_zone` null
- **THEN** the response is 422 with field "time_zone"

#### Scenario: Turned off in mode Scheduled
- **WHEN** the mode is Scheduled and a client puts `enabled` false
- **THEN** the response is 409 with code "schedule_mode_active" and nothing changes

#### Scenario: Largest body
- **WHEN** a client puts 6 slots, a goal and a zone with a name of 40 characters
- **THEN** the body fits in the 1024 bytes of a request

### Requirement: Mode Scheduled in the API
`POST /api/v1/commands/mode` SHALL accept `scheduled`, and SHALL answer 409 `schedule_off` while the schedule is off. The state SHALL report the mode `scheduled`, and the gate as `schedule` wherever closed gates are listed.

#### Scenario: Schedule off
- **WHEN** a client posts {"mode": "scheduled"} while the schedule is off
- **THEN** the response is 409 with code "schedule_off" and the mode is unchanged

### Requirement: Boost commands
`POST /api/v1/commands/boost` SHALL take `duration_s` and start a Boost; `POST /api/v1/commands/stop-boost` SHALL end it, and SHALL succeed when none runs. Both SHALL need no installer session. Refusals SHALL be 422 `duration_out_of_range` with its bounds, 409 `mode_off`, 409 `gate_closed`, 409 `controller_disabled`, and 409 `boost_not_needed` in mode Normal.

#### Scenario: Two hours
- **WHEN** a client posts {"duration_s": 7200} in mode Solar
- **THEN** the response is 200 and the state reports `boost_left_s` 7200 or slightly less

#### Scenario: Mode Normal
- **WHEN** a client posts a Boost in mode Normal
- **THEN** the response is 409 with code "boost_not_needed"

### Requirement: State reports the schedule and the Boost
The state SHALL carry `boost_left_s`, null without a Boost, and `schedule` with `enabled`, `rev`, `in_slot`, `goal_reached`, and, in minutes of the local week from Monday 00:00, `now_minute` and `next_minute`, the next time at which `in_slot` changes. `in_slot`, `now_minute` and `next_minute` SHALL be null while the time is unknown, and `next_minute` SHALL be null when nothing changes in a week.

#### Scenario: Waiting for the night
- **WHEN** it is Tuesday 19:00 local time and the only slot is every day 22:00 to 06:00
- **THEN** `in_slot` is false, `now_minute` is 2580 and `next_minute` is 2760

#### Scenario: Time unknown
- **WHEN** the mode is Scheduled and the clock is unset
- **THEN** the three fields are null, `clock.state` is `unset`, and the closed gates list `schedule`

#### Scenario: Client that does not know them
- **WHEN** a client written before this change reads the state
- **THEN** every field it knew has the same name and meaning

## MODIFIED Requirements

### Requirement: Commands map one-to-one to charger commands
Each command endpoint SHALL submit exactly one charger command (mode, permanent limit, temporary limit, clear temporary limit, session limit, clear session limit, Boost, stop Boost, pause, resume) and SHALL return 200 with the settings revision when accepted. Handlers SHALL NOT apply limits, gates or timing rules themselves.

#### Scenario: User lowers the limit during a charge
- **WHEN** a client posts {"limit_ma": 10000} to /api/v1/commands/permanent-limit while charging at 16000 mA
- **THEN** the response is 200 with the new settings_rev and the next control frame sets 10 A

#### Scenario: Mode Off
- **WHEN** a client posts {"mode": "off"} to /api/v1/commands/mode
- **THEN** the response is 200 and the state reports mode "off" and status paused by "mode_off" once the controller confirms
