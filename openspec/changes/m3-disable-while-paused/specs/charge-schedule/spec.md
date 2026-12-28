## MODIFIED Requirements

### Requirement: Mode Scheduled charges in the slots
In mode Scheduled and in a slot, once the delay of "A slot can start after a random delay" has passed, Nova SHALL decide as in mode Normal. Outside every slot, without the sun option, the gate "waiting for the schedule" SHALL be closed, except during the short charge of `vehicle-wake`. At the end of a slot the charge SHALL pause; at the start of the next one it SHALL resume by the rules of a pause by Nova.

#### Scenario: Plugged in the evening
- **WHEN** the mode is Scheduled with a slot 22:00 to 06:00, the short charge of `vehicle-wake` is off, and a car is plugged in at 19:00
- **THEN** it is paused by Nova for the gate "waiting for the schedule", and with no random start window, charging starts between 22:00:00 and 22:01:00

#### Scenario: End of the slot
- **WHEN** a charge runs at 06:00 when the slot ends, without the sun option
- **THEN** `$FS` is sent by 06:00:04, and charging starts by itself at the next slot if the car is still connected

#### Scenario: User pause before the slot
- **WHEN** the user paused the charge at 21:00 and the slot starts at 22:00
- **THEN** no `$FE` is sent until the user resumes

#### Scenario: Load shedding in a slot
- **WHEN** the load shedding cap is 0 mA during a slot
- **THEN** the charge is paused as in mode Normal
