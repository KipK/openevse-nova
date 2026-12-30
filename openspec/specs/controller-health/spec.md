# controller-health Specification

## Purpose

Defines what Nova reports about the controller's own protections: which safety checks are on, how often a fault was counted, and when the controller lowers the charging current because it is hot.

## Requirements

### Requirement: Each safety check has a reported state
Nova SHALL report each safety check of the controller (diode, ventilation, ground, stuck relay, GFCI self-test, temperature, over-current, boot lock) as on, off or not reported, from the settings flags last read. A flag that says disabled SHALL give off. Any other SHALL give on when the version starts with three numbers and its build has the check, whatever its suffix; otherwise not reported.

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

### Requirement: A disabled check gives a lasting warning, except the GFCI self-test
While at least one check other than the GFCI self-test is off, Nova SHALL keep the warning `safety_check_disabled` active. A disabled GFCI self-test SHALL be reported as off and SHALL NOT raise a warning.

#### Scenario: Ground check off
- **WHEN** the controller reports the ground check disabled
- **THEN** the warning is active until a later reading shows the check on

#### Scenario: Only the GFCI self-test off
- **WHEN** the GFCI self-test is the only check that is off
- **THEN** it is reported as off and no warning is active

### Requirement: Fault counters are reported
Nova SHALL report the counts of GFCI trips, missing grounds and stuck relays that the controller keeps, or nothing for the three until they are read. A failed reading SHALL keep the last counts and SHALL NOT affect charging.

#### Scenario: Counts read
- **WHEN** the controller answers `0 e 0` to `$GF`
- **THEN** the counts are 0 GFCI trips, 14 missing grounds and 0 stuck relays

#### Scenario: Controller refuses the command
- **WHEN** the controller refuses `$GF`
- **THEN** no count is reported and charging goes on as before

### Requirement: A current lowered by temperature is reported
Nova SHALL report the charge as reduced by temperature, with the current applied and the warning `temperature_limited`, while a hot controller, in state 0x02 or 0x03 and not paused, applies less than both the last current it answered to in this boot (`$SC`) and its maximum of `$GC`, cable rating included. The report SHALL change neither the permitted current nor any command.

#### Scenario: Controller throttles
- **WHEN** Nova asked for 20 A, the controller maximum is 24 A, the current applied falls to 12 A and the controller is at 66.0 °C
- **THEN** the charge is reported as reduced to 12000 mA by temperature and the permitted current stays 20000 mA

#### Scenario: Request refused while hot
- **WHEN** the controller applies 10 A at 66.0 °C, the target goes from 10 to 16 A and `$SC` is answered `$NK 10`
- **THEN** the charge is reported as reduced to 10000 mA from that answer on

#### Scenario: Target already low
- **WHEN** Nova asks for 6 A for the sun and the controller is at 66.0 °C and applies 6 A
- **THEN** nothing is reported as reduced

#### Scenario: Same commands hot or cold
- **WHEN** the same sequence of events is played with a controller at 66.0 °C and at 30.0 °C, the current applied being the same
- **THEN** the permitted current, the gates and the frames sent are the same

#### Scenario: Current restored
- **WHEN** the controller is back at the current Nova asked for
- **THEN** the report and the warning end at that reading

#### Scenario: Cable below the target
- **WHEN** a 13 A cable limits the controller maximum to 13 A, 13 A are applied and the controller is at 66.0 °C
- **THEN** the charge is not reported as reduced by temperature

### Requirement: Only a recent temperature makes the controller hot
The controller SHALL count as hot while a temperature that is not stale is above the value at which it restores its current: 62.0 °C, or 60.0 °C for the infrared sensor. It SHALL NOT count as hot while its temperature check is off, or while the link is not synced or its data is outdated.

#### Scenario: Cooling
- **WHEN** the charge is reduced and the ambient sensor goes from 66.0 to 63.0 °C, the current applied being still 12 A
- **THEN** the charge is still reported as reduced

#### Scenario: Cold controller at a lower current
- **WHEN** the current applied is below what Nova asked for and the controller is at 30.0 °C
- **THEN** the charge is not reported as reduced by temperature

#### Scenario: Old temperature
- **WHEN** the last temperature reading is stale
- **THEN** the charge is not reported as reduced by temperature

#### Scenario: Temperature check off
- **WHEN** the temperature check of the controller is off and a sensor reads 66.0 °C
- **THEN** the charge is not reported as reduced by temperature
