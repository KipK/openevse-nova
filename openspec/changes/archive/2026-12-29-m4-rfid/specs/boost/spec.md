## MODIFIED Requirements

### Requirement: What ends a Boost
A Boost SHALL end at its time if it has one, at a stop command, at a change of mode, at a pause by command or by the button, at a badge stop, when the vehicle is unplugged, and at any restart of Nova. A fault, a link cut, a controller reboot, load shedding, a slot edge, or a session limit reached SHALL NOT end it.

#### Scenario: Unplugged
- **WHEN** a Boost of 14400 s runs, the car is unplugged after 3600 s, and another car is plugged in
- **THEN** no Boost runs and the mode decides for the second car

#### Scenario: Pause by the button
- **WHEN** a short press pauses a boosted charge, and another press resumes it a minute later in mode Scheduled outside the slots
- **THEN** no Boost runs and the charge waits for the slot

#### Scenario: Session limit during a Boost
- **WHEN** a Boost of 14400 s runs with a session limit of 10000 Wh, reached after 7200 s
- **THEN** the charge pauses for the session limit, the state still shows the Boost, and a pause command then ends the Boost

#### Scenario: Power cut
- **WHEN** a Boost runs in mode Solar without sun and power is cut, then restored
- **THEN** no Boost runs and the charge waits for the sun

#### Scenario: Same mode again
- **WHEN** a Boost runs in mode Solar and a client sets mode Solar again
- **THEN** the Boost goes on

#### Scenario: Stop at the charger
- **WHEN** the driver stops a boosted charge by badge
- **THEN** the Boost ends in the same control turn, the target is pause and a later slot cannot restart the car without new permission
