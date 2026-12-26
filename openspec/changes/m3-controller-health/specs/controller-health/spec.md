## Purpose

Defines what Nova reports about the controller's own protections: which safety checks are on, how often a fault was counted, and when the controller lowers the charging current because it is hot.

## ADDED Requirements

### Requirement: Each safety check has a reported state
Nova SHALL report each safety check of the controller (diode, ventilation, ground, stuck relay, GFCI self-test, temperature, over-current, boot lock) as on, off or not reported, from the settings flags read at the last sync or feature change. A check whose flag the controller generation does not have SHALL be not reported, never on.

#### Scenario: All checks on
- **WHEN** a v9 controller reports no disabled check
- **THEN** the eight checks are on

#### Scenario: Older controller
- **WHEN** the controller is of generation 8
- **THEN** over-current and boot lock are not reported

#### Scenario: Before the first sync
- **WHEN** Nova has not read the settings since it started
- **THEN** every check is not reported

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
Nova SHALL report the charge as reduced by temperature, with the current applied, while all of this holds: the link is synced, a vehicle is connected and the controller is not paused, the current read from the controller is below the current Nova asked for, the controller maximum and the cable rating, and a temperature read at most 60000 ms ago is above 60.0 °C. It SHALL raise the warning `temperature_limited`. It SHALL change neither the permitted current nor any command.

#### Scenario: Controller throttles
- **WHEN** Nova asked for 20 A, the controller maximum is 24 A, `$GC` reads 12 A and the controller is at 66.0 °C
- **THEN** the charge is reported as reduced to 12000 mA by temperature and the permitted current stays 20000 mA

#### Scenario: Cooled down
- **WHEN** the controller is back at the current Nova asked for
- **THEN** the report and the warning end at that reading

#### Scenario: Target already low
- **WHEN** Nova asks for 6 A for the sun and the controller is at 66.0 °C and applies 6 A
- **THEN** nothing is reported as reduced

#### Scenario: Cold controller at a lower current
- **WHEN** `$GC` reads less than Nova asked for and the controller is at 30.0 °C
- **THEN** the charge is not reported as reduced by temperature

#### Scenario: No recent temperature
- **WHEN** the last temperature was read more than 60000 ms ago
- **THEN** the charge is not reported as reduced by temperature
