# Spec Delta

## ADDED Requirements

### Requirement: A restart stores the unsaved user settings
Before a restart that Nova makes, requested, unattended or after an update, an unsaved change of the user settings (mode, current limits, session limit, schedule) SHALL be due at once, whatever its delay in normal use, while at least 5000 ms of the restart's wait are left. The limit of that wait SHALL NOT change.

#### Scenario: Restart right after a new current limit
- **WHEN** a user changes the permanent limit from 14000 mA to 16000 mA and an installer requests a restart 12 s later, with flash writes succeeding
- **THEN** the unit restarts with a permanent limit of 16000 mA

#### Scenario: Restart right after a new schedule
- **WHEN** a user changes the schedule and a restart is requested 12 s later, with flash writes succeeding
- **THEN** the unit restarts with the new schedule

#### Scenario: Update right after a lower limit
- **WHEN** a user changes the permanent limit from 14000 mA to 8000 mA 12 s before the restart of an update, with flash writes succeeding
- **THEN** the new image starts with a permanent limit of 8000 mA

#### Scenario: Restart with an unsaved limit and energy to save
- **WHEN** a restart is requested during a charge, 12 s after a change of the permanent limit, with flash writes succeeding
- **THEN** the limit is stored, then the meter, then the unit restarts

#### Scenario: Unsaved limit with storage that fails
- **WHEN** a restart is requested 12 s after a change of the permanent limit and every flash write fails
- **THEN** the unit restarts at most 10000 ms after the request, with the values last stored
