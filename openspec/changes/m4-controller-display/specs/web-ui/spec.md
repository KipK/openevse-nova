## ADDED Requirements

### Requirement: Display settings
Settings SHALL offer a "Display" section that shows only the switch while the option is off, then the language, the clock format and the backlight delay.

#### Scenario: Turned on
- **WHEN** the user turns the display option on
- **THEN** the language offered first is the one of the page

#### Scenario: No time zone
- **WHEN** no time zone is stored
- **THEN** the page says that the time will not be shown
