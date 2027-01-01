## MODIFIED Requirements

### Requirement: A shedding pause obeys the other pauses
A shedding pause SHALL NOT end, hide or shorten a pause held by the user, mode Off or a firmware update. A resume command during a shedding pause SHALL be refused like behind any closed gate, unless it gives the start of `manual-start`: it is then accepted and the charge deferred. The end of a shedding pause SHALL NOT resume a charge paused by the user.

#### Scenario: User pause during a shedding pause
- **WHEN** the user paused the charge, then the shedding fallback `stop` starts and ends
- **THEN** no `$FE` is sent until the user resumes

#### Scenario: Off then Normal during a shedding pause
- **WHEN** Nova holds a shedding pause and the user sets mode Off, then mode Normal
- **THEN** mode Normal is accepted, and one `$FE` is sent only after the shedding pause has ended and the resume dwell has passed

#### Scenario: Update during a shedding pause
- **WHEN** a Nova update restarts the unit during a shedding pause confirmed by the controller, and the readings are live again after the restart
- **THEN** the pause is Nova's own, and one `$FE` is sent after the resume dwell

#### Scenario: Start during a shedding pause
- **WHEN** a car waits by `manual-start` while the shedding cap is below 6000 mA, and a resume command arrives
- **THEN** it is accepted, no `$FE` is sent during the shedding pause, and one is sent once the pause has ended and the resume dwell has passed

#### Scenario: Resume of a started charge during a shedding pause
- **WHEN** the start was already given and a resume command arrives during the shedding pause
- **THEN** it is refused with the closed gate "permitted current below 6000 mA", and the start stays
