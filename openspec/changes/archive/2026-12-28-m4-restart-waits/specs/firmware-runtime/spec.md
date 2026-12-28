# Spec Delta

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
- **WHEN** a restart is requested while a user-settings write is due and every flash write fails
- **THEN** the unit restarts 10000 ms after the request, with the values last stored
