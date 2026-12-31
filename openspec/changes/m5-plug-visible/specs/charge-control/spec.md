## ADDED Requirements

### Requirement: A charger that its vehicle left is reported free at once
With the vehicle known to be absent and every gate open, a pause that only waits for the resume dwell, the minimum off time or the wake of the controller SHALL be reported as disconnected. An unknown vehicle presence SHALL change nothing.

#### Scenario: Unplugged after a reached limit
- **WHEN** a session limit paused the charge and the vehicle is unplugged
- **THEN** the status is "disconnected" once the limit has ended, while the controller still sleeps, and the pause can still be handed over to the next Nova start

#### Scenario: Unplugged in mode Off or during a user pause
- **WHEN** the vehicle is unplugged in mode Off or during a user pause
- **THEN** the status stays "paused by Nova" with that cause
