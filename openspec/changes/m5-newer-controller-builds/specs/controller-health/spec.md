## MODIFIED Requirements

### Requirement: Each safety check has a reported state
Nova SHALL report each safety check of the controller (diode, ventilation, ground, stuck relay, GFCI self-test, temperature, over-current, boot lock) as on, off or not reported, from the settings flags last read. A flag that says disabled SHALL give off. Any other SHALL give on when the version starts with a readable number and its build has the check, whatever its suffix; otherwise not reported.

#### Scenario: All checks on
- **WHEN** a v9 controller reports no disabled check
- **THEN** the eight checks are on

#### Scenario: Newer version or build
- **WHEN** the controller is `9.4.3.core.lcd` or `10.0.0` and reports only the ground check disabled
- **THEN** the ground check is off and the seven others are on

#### Scenario: Older controller
- **WHEN** the controller is of generation 8
- **THEN** over-current and boot lock are not reported

#### Scenario: Build without a boot lock
- **WHEN** the controller is `9.0.0.noWIFI` and reports no disabled check
- **THEN** the boot lock is not reported and the seven others are on

#### Scenario: Untested version
- **WHEN** the version does not start with three numbers, and only the ground check is reported disabled
- **THEN** the ground check is off, with its warning, and the seven others are not reported

#### Scenario: Before the first sync
- **WHEN** Nova has not read the settings since it started
- **THEN** every check is not reported

#### Scenario: Temperature check off on a v9 controller
- **WHEN** a v9 controller reports the temperature check disabled and nothing else
- **THEN** the temperature check and the over-current check are off: some controllers keep both in this one flag
