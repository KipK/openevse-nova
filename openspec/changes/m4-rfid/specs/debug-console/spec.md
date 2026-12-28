## ADDED Requirements

### Requirement: The console cannot grant access
While the RFID gate is closed Nova SHALL refuse a console `$FE` at submission and again before transmission with 409 `command_refused` and reason `rfid`. A console command SHALL never count as a remote Resume.

#### Scenario: Diagnostic wake
- **WHEN** remote start is enabled and an installer asks the console to wake a car without permission
- **THEN** the request is refused and no wake is sent

#### Scenario: Revoked before transmission
- **WHEN** the gate closes while a console wake waits behind a poll
- **THEN** the wake is refused before it leaves the link
