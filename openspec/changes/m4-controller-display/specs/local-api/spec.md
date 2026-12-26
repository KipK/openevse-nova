## ADDED Requirements

### Requirement: Display resource
`GET` and `PUT /api/v1/display` SHALL read and store `enabled`, `language` (`en` or `fr`), `clock_24h` and `backlight_delay_s`, without an installer session, applied at once. An invalid value SHALL answer 422 `invalid_field` with its name and change nothing.

#### Scenario: Stored
- **WHEN** a client turns the display on in French
- **THEN** the response is 200 and the display changes without a restart

#### Scenario: Unknown language
- **WHEN** a client puts the language `de`
- **THEN** the response is 422 with field "language"
