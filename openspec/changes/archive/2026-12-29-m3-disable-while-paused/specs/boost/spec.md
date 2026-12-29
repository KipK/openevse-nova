## MODIFIED Requirements

### Requirement: Starting a Boost is a resume
A Boost SHALL be accepted when a resume would be, judged as if the Boost already ran, and SHALL then have the effects of a resume: it ends a user pause, an external stop and a reached session limit, also when it replaces a running Boost. Within the minimum off time it SHALL be accepted and the start deferred. In mode Off, with another gate closed, or in state 0xFF not from `vehicle-wake`, it SHALL be refused and change nothing. In mode Normal it SHALL be refused as useless.

#### Scenario: After a user pause
- **WHEN** the user paused the charge an hour ago in mode Solar and starts a Boost with no sun
- **THEN** the pause ends and `$FE` is sent

#### Scenario: Just after the end of a slot
- **WHEN** a slot ended 10 s ago and the user starts a Boost
- **THEN** it is accepted, `$FE` is sent when the minimum off time ends, and the state shows that time

#### Scenario: Session limit reached
- **WHEN** a session limit is reached and the user starts a Boost
- **THEN** the session limit ends and the charge resumes

#### Scenario: Sent again after the session limit
- **WHEN** a Boost of 14400 s runs, a session limit was reached 60 s ago, and a client sends the same Boost
- **THEN** no session limit is in force, `$FE` is sent, and the Boost ends 14400 s after the second request

#### Scenario: Sent again before the session limit
- **WHEN** a Boost runs with a session limit of 10000 Wh, of which 9900 Wh are counted, and a client sends the same Boost
- **THEN** the session limit stays, and the charge pauses at 10000 Wh

#### Scenario: Sent again behind load shedding
- **WHEN** a Boost runs, its session limit is reached, the load shedding cap is 0 mA, and a client sends the same Boost
- **THEN** it is refused with the closed gate, the session limit stays reached, and the first Boost keeps its end

#### Scenario: Heartbeat unavailable
- **WHEN** the heartbeat gate is closed and the user starts a Boost
- **THEN** it is refused with the closed gate, and no Boost runs

#### Scenario: Mode Normal
- **WHEN** a Boost is requested in mode Normal
- **THEN** it is refused with reason "nothing to boost"
