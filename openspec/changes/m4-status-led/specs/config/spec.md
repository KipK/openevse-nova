## ADDED Requirements

### Requirement: LED settings are kept
The brightness (0 to 100 %, 40 by default), the rest brightness (0 to 100 %, 0 by default) and the rest delay (0 to 3600 s, 60 by default, 0 for never) SHALL be optional entries of the settings. Unreadable settings SHALL read as the defaults.

#### Scenario: Restart
- **WHEN** the brightness is set to 20 % and Nova restarts
- **THEN** it is 20 %
