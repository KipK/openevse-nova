## ADDED Requirements

### Requirement: LED resource
`GET` and `PUT /api/v1/led` SHALL read and store `brightness_pct`, `rest_brightness_pct` and `rest_delay_s`, without an installer session, applied at once. A value out of range SHALL answer 422 `invalid_field` with its name and change nothing.

#### Scenario: Stored and applied
- **WHEN** a client puts a brightness of 20 %
- **THEN** the response is 200 and the LEDs change without a restart

#### Scenario: Out of range
- **WHEN** a client puts a brightness of 101 %
- **THEN** the response is 422 with field "brightness_pct"
