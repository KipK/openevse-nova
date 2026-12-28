# Spec Delta

## MODIFIED Requirements

### Requirement: The history never holds up the charger
The history SHALL NOT change a charge, a pause, a limit, a command or the times of the meter saves. A write or an erase of the history SHALL start only when no setting, mode or meter save is due, one flash operation at a time. A failed write SHALL keep the session in the list, SHALL be tried again after a later meter store, and SHALL have no other effect.

#### Scenario: Off while sessions wait
- **WHEN** mode Off is commanded while two sessions wait to be stored
- **THEN** mode Off is stored before the next of them

#### Scenario: History cannot be written
- **WHEN** every write of the history fails
- **THEN** charging, settings and meter saves go on as before, and the sessions of this run stay listed until the restart

#### Scenario: No data partition
- **WHEN** the partition table has no usable data partition
- **THEN** Nova starts and charges normally, and the list holds the sessions since the start

#### Scenario: Restart asked after an unplug
- **WHEN** a restart is asked 10 s after a session closed, with no user write pending and flash writes succeeding
- **THEN** the session is stored before the restart, within the 10000 ms limit of a restart

#### Scenario: Restart with little time left
- **WHEN** a restart was asked, a session waits to be stored and less than 5000 ms of the 10000 ms are left
- **THEN** no flash operation of the history starts

#### Scenario: Off during the last write before a restart
- **WHEN** a restart was asked, a write of the history starts with 5000 ms left and mode Off is commanded during it
- **THEN** mode Off is stored before the restart

#### Scenario: Data partition that cannot be read at boot
- **WHEN** the two sectors cannot be read at boot
- **THEN** the list holds the sessions since the start, and nothing is written to the two sectors except by a factory reset
