## ADDED Requirements

### Requirement: Console run-state commands are refused during a firmware update hold
While the firmware update gate is closed within its bound, a console `$FE`, `$FD` or `$FR` SHALL be refused with 409 `command_refused` and reason `firmware_update`, both when it is accepted and when the link is about to send it, and no such frame SHALL be written. Console reads, `$FS` and `$SC <amps> V` SHALL keep their own rules.

#### Scenario: Console resume during an update hold
- **WHEN** a held Nova upload is in progress, the console option is on, and an installer sends `$FE`
- **THEN** the answer is 409 `command_refused` with reason `firmware_update`, and no `$FE` frame is written

#### Scenario: Console restart and disable during an update hold
- **WHEN** a held Nova upload is in progress, the console option is on, and an installer sends `$FR`, then `$FD`
- **THEN** each is answered 409 `command_refused` with reason `firmware_update`, and neither frame is written

#### Scenario: Update hold raised while a console resume waits
- **WHEN** an installer's console `$FE` was accepted and waits for the link, and an update hold is raised before the link picks it
- **THEN** no `$FE` frame is written and the answer is 409 `command_refused` with reason `firmware_update`
