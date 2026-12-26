## ADDED Requirements

### Requirement: Option to disable while paused in the API
`GET` and `PUT /api/v1/installer/pause` SHALL read and store `disable_controller`, with an installer session. In the state, a pause of Nova with the controller disabled SHALL keep its status "paused" and its cause; `vehicle_connected` SHALL be null.

#### Scenario: Paused and disabled
- **WHEN** the user paused the charge and Nova disabled the controller
- **THEN** the status is paused by the user, not "disabled", and `vehicle_connected` is null

#### Scenario: Without a session
- **WHEN** a client without an installer session puts the option
- **THEN** the response is 401 and nothing changes
