## MODIFIED Requirements

### Requirement: One session limit at a time
Nova SHALL accept a session limit as a charging time of 300 to 86400 s, an energy of 1000 to 200000 Wh, a state of charge of 1 to 100 %, or a range of 10 to 1000 km or mi, and SHALL refuse any other value with its bounds. Setting one SHALL replace the one in force, reached or not, except a reached vehicle limit asked again. It SHALL be accepted in every mode, during a pause, and with no vehicle connected. Setting or removing one SHALL end no user pause.

#### Scenario: Energy replaces time
- **WHEN** a limit of 7200 s is in force with 1800 s counted, and a limit of 10000 Wh is set
- **THEN** the only limit is 10000 Wh with 0 Wh counted

#### Scenario: State of charge replaces energy
- **WHEN** a limit of 10000 Wh is in force and a limit of 80 % is set with the state of charge available
- **THEN** the only limit is 80 %

#### Scenario: Out of range
- **WHEN** a limit of 200 s, of 250000 Wh, of 101 % or of 5 km is requested
- **THEN** it is refused with its bounds and the limit in force is unchanged

#### Scenario: Set during a user pause
- **WHEN** the user paused the charge and sets a limit of 7200 s
- **THEN** the limit is accepted and the user pause stays

### Requirement: Removing or replacing a reached limit reopens its gate
When a reached limit is removed or replaced, the gate SHALL open and the charge SHALL resume by the rules of a pause by Nova: after the resume dwell, with every gate open, and with no user pause. Setting a limit of the same kind and unit as a reached limit by state of charge or range, with a target at or below it, SHALL be accepted and SHALL change nothing: the limit stays reached and the gate closed.

#### Scenario: Ten more kilowatt-hours
- **WHEN** a limit of 10000 Wh is reached and the user sets a new limit of 10000 Wh
- **THEN** the charge resumes by itself after the resume dwell and pauses again 10000 Wh later

#### Scenario: Removed while the user paused
- **WHEN** the limit is reached, the user then pauses the charge, and removes the limit
- **THEN** the charge stays paused by the user

#### Scenario: Same limit repeated after a retained value
- **WHEN** a limit of 80 % is reached, the broker replays a retained `80`, and an automation sets 80 % again
- **THEN** the command is accepted, the limit stays reached, and the charge stays paused

#### Scenario: Same limit repeated at a lower value
- **WHEN** a limit of 80 % is reached, a live `79` arrives, and 80 % is set again
- **THEN** the limit stays reached and no `$FE` is sent

#### Scenario: Lower target
- **WHEN** a limit of 80 % is reached and a limit of 70 % is set
- **THEN** the command is accepted, and the limit reached is still the one of 80 %

#### Scenario: Higher target
- **WHEN** a limit of 80 % is reached with 80 % known, and a limit of 90 % is set
- **THEN** the charge resumes by itself after the resume dwell, and pauses again at 90 %
