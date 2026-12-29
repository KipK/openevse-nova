## MODIFIED Requirements

### Requirement: Nothing resumes a charge during a shedding pause
While the shedding cap is below 6000 mA, Nova SHALL send neither `$FE` nor an `$SB` that ends the pause for any command, button press, mode change or controller reboot. An installer's console command keeps its own rules.

#### Scenario: Commands during a shedding pause
- **WHEN** random commands, button presses, mode changes and controller reboots arrive while the shedding cap is below 6000 mA
- **THEN** no `$FE` and no `$SB` that ends the pause is sent until the cap is 6000 mA or more
