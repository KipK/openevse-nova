## ADDED Requirements

### Requirement: The front button lock is kept
The lock SHALL be an optional entry of the user settings, off by default. It SHALL survive a restart and be cleared by a factory reset. If the user settings cannot be read, the button SHALL be unlocked.

#### Scenario: Restart
- **WHEN** the button is locked and Nova restarts
- **THEN** it is locked

#### Scenario: Settings unreadable
- **WHEN** the user settings are unreadable at start
- **THEN** the button is unlocked and mode Off applies as today
