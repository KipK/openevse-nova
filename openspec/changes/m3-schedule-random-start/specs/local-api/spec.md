## ADDED Requirements

### Requirement: Random start window in the schedule resource
The schedule resource SHALL include `random_start_min`, 0 to 60. A `PUT` without it SHALL set 0. Another value SHALL answer 422 `invalid_field` with its name and change nothing.

#### Scenario: Stored
- **WHEN** a client puts a schedule with `random_start_min` 30
- **THEN** the response is 200 and `GET` returns 30

#### Scenario: Too long
- **WHEN** a client puts `random_start_min` 61
- **THEN** the response is 422 with field "random_start_min"

#### Scenario: Client that does not know it
- **WHEN** a client puts a schedule without `random_start_min`
- **THEN** the response is 200 and the window is 0
