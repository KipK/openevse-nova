# Spec Delta

## MODIFIED Requirements

### Requirement: Permission gates are AND-ed
Charging SHALL be allowed only when every gate is open. Gates: mode Off, controller fault, heartbeat unavailable, unsupported controller, installer configuration invalid, permitted current below 6000 mA, firmware update, session limit reached. Every closed gate SHALL be reported. No cap or request SHALL reopen a closed gate.

#### Scenario: Mode Off and controller fault together
- **WHEN** the mode is Off and the controller reports a GFCI fault
- **THEN** charging is not allowed and both closed gates are reported

#### Scenario: Higher user limit does not reopen a gate
- **WHEN** the mode is Off and the user raises the limit to 32000 mA
- **THEN** charging is still not allowed

#### Scenario: Firmware update gate
- **WHEN** a firmware update hold is in force and every other gate is open
- **THEN** charging is not allowed, the target is pause, and the closed gate "firmware update" is reported

#### Scenario: Session limit gate
- **WHEN** a session limit is reached and every other gate is open
- **THEN** charging is not allowed, the target is pause, and the closed gate "session limit reached" is reported
