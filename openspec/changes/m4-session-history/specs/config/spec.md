## ADDED Requirements

### Requirement: Carry a history checkpoint on existing meter writes
Nova SHALL carry a history generation, the highest qualifying close number covered by the saved meter and the open session's known UTC start in an optional Energy entry. History SHALL NOT trigger a meter save, change its priority, delay a reset or import, or prevent saving the meter. Missing metadata SHALL leave older meter values readable with unknown start and no accessible previous generation.

#### Scenario: Upgrade with open meter [L1]
- **WHEN** an older record contains an open session without history metadata
- **THEN** its counters survive, its start is unknown and boot alone causes no rewrite

#### Scenario: Staged save before departure [L1]
- **WHEN** a save of an open session completes after a later close was observed
- **THEN** only the close numbers captured with that save become eligible for journal storage and the later row remains pending

#### Scenario: No extra meter writes [L1, L2]
- **WHEN** 3 s plug flaps, two real closes inside 60 s and a 3600 s charge are replayed with and without history
- **THEN** the same meter saves are due at the same times in both runs

### Requirement: Factory reset invalidates session history
Only the confirmed installer factory reset SHALL clear history. Nova SHALL freeze history at reset start and invalidate all rows by erasing the meter in the existing safe reset order. A completed reset SHALL leave no accessible old history, even after recommissioning. Reset SHALL NOT depend on writing or erasing history storage.

#### Scenario: Journal failure during reset [L1, L2]
- **WHEN** the history area is unwritable during factory reset but configuration storage works
- **THEN** Off is stored first, the meter erase invalidates history, credentials are erased last and reset completes

#### Scenario: Interrupted owner transfer [L1]
- **WHEN** power fails after the meter erase but before installer removal
- **THEN** old rows remain invisible after restart and the existing Off and claim protections hold

#### Scenario: Transfer to a new owner [L1, L2]
- **WHEN** a factory reset completes with pending and committed rows and the unit is later recommissioned
- **THEN** the first new session starts a different history and neither kind of old row reappears

#### Scenario: Recovery overlaps reset [L1, L2]
- **WHEN** a scan or a pending response from the previous generation completes after the reset erases Energy
- **THEN** the revision has changed, no unsent old page is served and the old rows cannot repopulate RAM
