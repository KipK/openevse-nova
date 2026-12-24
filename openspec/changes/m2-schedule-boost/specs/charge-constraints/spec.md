# Spec Delta

## MODIFIED Requirements

### Requirement: Permission gates are AND-ed
Charging SHALL be allowed only when every gate is open. Gates: mode Off, controller fault, heartbeat unavailable, unsupported controller, installer configuration invalid, permitted current below 6000 mA, firmware update, session limit reached, waiting for the schedule. Every closed gate SHALL be reported. No cap or request SHALL reopen a closed gate.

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

#### Scenario: Schedule gate
- **WHEN** the mode is Scheduled, no slot is in force, the sun option is off, and every other gate is open
- **THEN** charging is not allowed, the target is pause, and the closed gate "waiting for the schedule" is reported

### Requirement: The solar cap exists only in mode Solar
The solar cap SHALL be active while the sun decides, and absent otherwise. The sun decides in mode Solar, and in mode Scheduled as "The sun may decide outside the slots" says; never during a Boost. It SHALL be 0 mA or at least 6000 mA. Handing the decision to the sun SHALL never raise the permitted current.

#### Scenario: Mode Normal
- **WHEN** the mode is Normal and the solar option is on, with any grid reading
- **THEN** the solar cap is absent and the permitted current is the same as with the option off

#### Scenario: Never above the other caps
- **WHEN** any sequence of readings, limits and faults is run in mode Solar
- **THEN** in every control turn the permitted current is at most the lowest of the other caps of that turn

#### Scenario: Start of a slot
- **WHEN** the sun decides in mode Scheduled and a slot starts with the goal not reached
- **THEN** the solar cap is absent from that control turn on, and every other cap applies

#### Scenario: Start of a slot with the goal reached
- **WHEN** the sun decides in mode Scheduled at 8 A, the goal is reached, and a slot starts
- **THEN** the solar cap stays active and the current does not rise
