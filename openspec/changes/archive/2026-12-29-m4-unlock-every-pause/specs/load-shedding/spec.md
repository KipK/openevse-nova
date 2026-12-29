## MODIFIED Requirements

### Requirement: A shedding pause obeys the other pauses
A shedding pause SHALL NOT end, hide or shorten a pause held by the user, mode Off or a firmware update. A resume command during a shedding pause SHALL be refused like behind any closed gate. The end of a shedding pause SHALL NOT resume a charge paused by the user.

#### Scenario: User pause during a shedding pause
- **WHEN** the user paused the charge, then the shedding fallback `stop` starts and ends
- **THEN** no `$FE` is sent until the user resumes

#### Scenario: Off then Normal during a shedding pause
- **WHEN** Nova holds a shedding pause and the user sets mode Off, then mode Normal
- **THEN** mode Normal is accepted, and one `$FE` is sent only after the shedding pause has ended and the resume dwell has passed

#### Scenario: Update during a shedding pause
- **WHEN** a Nova update restarts the unit during a shedding pause confirmed by the controller, and the readings are live again after the restart
- **THEN** the pause is Nova's own, and one `$FE` is sent after the resume dwell

### Requirement: Nothing resumes a charge during a shedding pause
While the shedding cap is below 6000 mA, Nova SHALL send neither `$FE` nor an `$SB` that ends the pause for any command, button press, mode change or controller reboot. An installer's console command keeps its own rules.

#### Scenario: Commands during a shedding pause
- **WHEN** random commands, button presses, mode changes and controller reboots arrive while the shedding cap is below 6000 mA
- **THEN** no `$FE` and no `$SB` that ends the pause is sent until the cap is 6000 mA or more
