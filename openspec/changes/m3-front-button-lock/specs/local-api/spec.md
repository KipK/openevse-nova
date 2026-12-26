## ADDED Requirements

### Requirement: Front button lock in the API
The state SHALL include `button_locked` beside `button_owned`. `PUT /api/v1/button` SHALL take `locked` and answer 200 with the value stored. Turning the lock on SHALL be refused with 409 `command_refused` while Nova does not own the button; turning it off SHALL always be accepted. It SHALL need no installer session.

#### Scenario: Lock
- **WHEN** a client puts `locked` true while Nova owns the button
- **THEN** the response is 200 and the state has `button_locked` true

#### Scenario: Controller without a button for Nova
- **WHEN** `button_owned` is false and a client puts `locked` true
- **THEN** the response is 409 `command_refused` and nothing changes
