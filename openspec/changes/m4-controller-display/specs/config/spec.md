## ADDED Requirements

### Requirement: Display settings are kept
The display option, its language, its clock format and its backlight delay SHALL be optional entries of the settings, by default off, English, 24 hours and 300 s. Unreadable settings SHALL read as the defaults.

#### Scenario: Settings unreadable
- **WHEN** the settings cannot be read at start
- **THEN** the display is left to the controller
