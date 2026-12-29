## MODIFIED Requirements

### Requirement: A controller setting is written only without a vehicle
Before a write, Nova SHALL read the controller state again. It SHALL write only if the last reading, checked right before the frame is sent, is state 0x01 or 0xFE without the vehicle flag and with the boot lock released. Otherwise it SHALL answer 409: `vehicle_connected` with a vehicle, `controller_state_unknown` when the link is not synced, the state is not read, or it does not tell.

#### Scenario: Vehicle connected
- **WHEN** the installer changes a setting while a vehicle is connected
- **THEN** the response is 409 `vehicle_connected` and nothing is written

#### Scenario: Charger paused by Nova
- **WHEN** the controller sleeps without a vehicle, its boot lock released, and the installer changes a setting
- **THEN** the setting is written

#### Scenario: Controller restarted in Off
- **WHEN** the controller sleeps with its boot lock shown and the installer turns the detection on
- **THEN** nothing is written and the response is 409 `controller_state_unknown`

#### Scenario: Only an older reading
- **WHEN** the last state reading shows no vehicle, and the state read for the request is not answered
- **THEN** nothing is written and the response is 409 `controller_state_unknown`

#### Scenario: Plugged in between the request and the frame
- **WHEN** the vehicle is plugged in after the request was accepted and before the frame left
- **THEN** the frame is not sent and the response is 409 `vehicle_connected`

#### Scenario: Link down
- **WHEN** the link to the controller is down
- **THEN** the response is 409 `controller_state_unknown` and nothing is sent

#### Scenario: Controller restarted, a minute later
- **WHEN** the controller, then Nova were restarted without a vehicle, and the installer changes the controller maximum a minute later
- **THEN** the setting is written
