# Spec Delta

## ADDED Requirements

### Requirement: A restart stores the unsaved user settings
Before a restart that Nova makes, requested, unattended or after an update, an unsaved change of the user settings (mode, current limits, session limit, schedule) SHALL be due at once, whatever its delay or rate limit in normal use, while the storage can be written and at least 5000 ms of the restart's wait are left. The limit of that wait SHALL NOT change.

#### Scenario: Restart right after a new current limit
- **WHEN** a user changes the permanent limit from 14000 mA to 16000 mA and an installer requests a restart 12 s later, with flash writes succeeding
- **THEN** the unit restarts with a permanent limit of 16000 mA

#### Scenario: Restart right after a new schedule
- **WHEN** a user changes the schedule and a restart is requested 12 s later, with flash writes succeeding
- **THEN** the unit restarts with the new schedule

#### Scenario: Update right after a lower limit
- **WHEN** a user changes the permanent limit from 14000 mA to 8000 mA 12 s before the restart of an update, with flash writes succeeding
- **THEN** the new image starts with a permanent limit of 8000 mA

#### Scenario: Restart right after a new session limit
- **WHEN** a user sets a session limit and a restart is requested 12 s later, with flash writes succeeding
- **THEN** the unit restarts with that limit in force

#### Scenario: Restart right after a mode held by its rate limit
- **WHEN** a user sets mode Normal less than 10000 ms after the last write of a mode that charges, and a restart is requested at once, with flash writes succeeding
- **THEN** the unit restarts in mode Normal

#### Scenario: Off during the write of a setting
- **WHEN** a restart waits for the write of a new limit, which takes 3300 ms, and mode Off is set meanwhile, with flash writes succeeding
- **THEN** the unit restarts in mode Off

#### Scenario: Restart with an unsaved limit and energy to save
- **WHEN** a restart is requested during a charge, 12 s after a change of the permanent limit, with flash writes succeeding
- **THEN** the limit is stored, then the meter, then the unit restarts

#### Scenario: Unsaved limit with storage that fails
- **WHEN** a restart is requested 12 s after a change of the permanent limit and every flash write fails
- **THEN** the write is tried again while 5000 ms of the wait are left, then the unit restarts, at most 10000 ms after the request, with the values last stored

## MODIFIED Requirements

### Requirement: Restart does not lose a stored Off
A restart requested through the API or by a completed factory reset SHALL wait, at most 10000 ms after the request or after the holds below, until the configuration layer has seen the charging core's state as of the request, no configuration store (garbage collection included) is in flight, and no user-settings write is due. It SHALL happen after the HTTP response has been written or its write timed out. A command answered before the request SHALL be visible to the configuration layer by then.

#### Scenario: Installer restart during a settings write
- **WHEN** an installer requests a restart while a configuration record is being written
- **THEN** the restart happens after that write completes, and the record reads back whole after the restart

#### Scenario: Restart right after mode Off
- **WHEN** a user sets mode Off and an installer requests a restart 100 ms later, with flash writes succeeding
- **THEN** the unit restarts in mode Off

#### Scenario: Restart with a slow configuration task
- **WHEN** a user sets mode Off, the configuration task is delayed by 500 ms, and an installer requests a restart right after the Off was answered
- **THEN** the unit restarts in mode Off

#### Scenario: Restart after a completed factory reset
- **WHEN** a factory reset completes its erase with flash writes succeeding
- **THEN** the unit restarts once the configuration layer has seen the state as of the request, without waiting out the 10000 ms bound

#### Scenario: Restart with nothing to store
- **WHEN** an installer requests a restart with no write pending
- **THEN** the unit restarts within 1000 ms of the end of the answer

#### Scenario: Restart behind a slow store
- **WHEN** a store that takes 3300 ms has just begun, a user sets mode Off and an installer requests a restart right after the Off was answered, with flash writes succeeding
- **THEN** the unit restarts in mode Off

#### Scenario: Storage that fails
- **WHEN** a restart is requested while a change to mode Off is not stored and every flash write fails
- **THEN** the unit restarts 10000 ms after the request, with the values last stored
