## MODIFIED Requirements

### Requirement: Schedule resource
`GET` and `PUT /api/v1/schedule` SHALL read and store the whole schedule: `enabled`, `slots` (each `days`, a bit per day with Monday as 1, `start_minute`, `end_minute`), `sun_outside`, `goal_wh` or null, `random_start_min`, and `time_zone` or null. `GET` SHALL need no session, `PUT` only while Schedule is not an open page. A `PUT` SHALL apply at once and answer 200 with what is stored; an invalid field SHALL answer 422 `invalid_field` with its name, and change nothing.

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

#### Scenario: Cleared
- **WHEN** a client puts `enabled` false, no slot, `sun_outside` false, `goal_wh` null, `random_start_min` 0 and `time_zone` null in mode Off
- **THEN** the response is 200 and `GET` returns the same document

#### Scenario: Largest body
- **WHEN** a client puts 6 slots, a goal, a random start window and a zone with a name of 40 characters
- **THEN** the body fits in the 1024 bytes of a request

## ADDED Requirements

### Requirement: Random start window in the schedule resource
`random_start_min` SHALL be 0 to 60 and, like every member of the document, required: without it a `PUT` SHALL answer 400 `invalid_body` and change nothing.

#### Scenario: Random start stored
- **WHEN** a client puts a schedule with `random_start_min` 30
- **THEN** the response is 200, `GET` returns 30, and `schedule.rev` in the state has increased

#### Scenario: Random start too long
- **WHEN** a client puts `random_start_min` 61
- **THEN** the response is 422 with field "random_start_min" and the schedule is unchanged

#### Scenario: Random start left out
- **WHEN** a client puts a schedule without `random_start_min`
- **THEN** the response is 400 and the schedule, its window included, is unchanged

### Requirement: The state counts a random delay as outside the slot
During the random delay of a start, `schedule.in_slot` SHALL be false. Before the slot and during the delay, `schedule.next_minute` SHALL be the end of the delay.

#### Scenario: Waiting for a delayed start
- **WHEN** it is Tuesday 21:00 local time, the slot is every day 22:00 to 06:00 and the delay of this start is 17 min
- **THEN** `in_slot` is false and `next_minute` is 2777

#### Scenario: During the delay
- **WHEN** it is 22:05 the same evening, then 22:17
- **THEN** `in_slot` is false and `next_minute` 2777, then `in_slot` is true and `next_minute` 3240
