# Spec Delta

## ADDED Requirements

### Requirement: The schedule is stored with the user settings
Whether the schedule is on, its slots, the sun option, the goal and the time zone SHALL be part of the user record. A change SHALL apply at once and be stored within 30000 ms, latest value first. It SHALL never delay or prevent a change to mode Off. An unreadable user record SHALL yield no schedule, no time zone, and mode Off.

#### Scenario: Schedule stored
- **WHEN** a schedule is saved and Nova restarts 31000 ms later
- **THEN** its slots, options and time zone are unchanged

#### Scenario: Schedule saved every second
- **WHEN** a client saves a different schedule every 1000 ms for 600000 ms
- **THEN** at most 21 user record writes happen, and the last holds the latest value

#### Scenario: Mode Scheduled right after the schedule
- **WHEN** a client turns the schedule on, sets mode Scheduled 100 ms later, and power is lost 1500 ms after that
- **THEN** Nova starts with both, never in mode Scheduled without its slots

#### Scenario: Off right after a schedule
- **WHEN** a schedule is saved and mode Off follows 100 ms later, with at least the 24 hot read cache lines available to storage
- **THEN** mode Off is stored within 1000 ms, with the schedule in the same record

#### Scenario: Damaged slot
- **WHEN** the stored record holds a slot or a time zone that the API would refuse
- **THEN** the record is unreadable and Nova starts by the rules of "Unreadable or missing records fail safe"

### Requirement: No record pairs mode Scheduled with a missing schedule
A user record SHALL never hold mode Scheduled with a schedule that is off, or that has no slot or no time zone: mode Off SHALL be written in its place, at once, with the latest schedule. A stored record that holds such a pair SHALL be unreadable.

#### Scenario: Both accepted at once
- **WHEN** a change to mode Scheduled and a schedule turned off are accepted in the same control turn, reach storage in either order, and power is lost after any of the writes that follow
- **THEN** no record holds the pair, and Nova starts in the mode stored before, or in mode Off

#### Scenario: Schedule turned on again
- **WHEN** mode Off was written in place of mode Scheduled and the user turns a schedule on
- **THEN** mode Scheduled is stored with that schedule, and Off is still stored within 1000 ms when it is chosen

#### Scenario: Pair in the stored record
- **WHEN** the stored record holds mode Scheduled and a schedule without a slot
- **THEN** Nova starts by the rules of "Unreadable or missing records fail safe"

### Requirement: A user record without a schedule keeps an older format
A user record SHALL be written in the oldest format that holds its value, so one with a default schedule (off, no slot, no goal, no sun option, no zone) SHALL be in a format that an image older than the schedule reads. Before the running image is marked valid, no format newer than the one read SHALL be written: the schedule SHALL be left out, mode Scheduled written as mode Off, and both stored after the mark. A change to Off SHALL never wait for it.

#### Scenario: Unit that never used a schedule
- **WHEN** a unit without a schedule changes its mode and limits, then goes back to an image older than the schedule
- **THEN** that image reads them

#### Scenario: Scheduled before the image mark
- **WHEN** the record was read in an older format, and the schedule and mode Scheduled are set before the updated image is marked valid
- **THEN** both are in force at once, both are stored once the image is marked valid, and a rollback before that starts in mode Off

#### Scenario: Cleared before the image mark
- **WHEN** an updated image reads a record with a schedule in mode Off and without a session limit, and the schedule is cleared before the image is marked valid
- **THEN** the record is written in the oldest format, which every image reads, and nothing is left to write at the mark

#### Scenario: Cleared before the image mark with a session limit
- **WHEN** the same record also holds a session limit
- **THEN** an image that knows session limits but no schedule reads the record written, session limit included

## MODIFIED Requirements

### Requirement: Settings survive a restart
Nova SHALL store user settings, installer settings, system settings and credentials as separate records and restore them at start. User settings SHALL be stored whenever they differ in value from the last stored settings, latest value first: a change to Off within 1000 ms (except "Storage latency when heap is low"), Normal to Scheduled or Solar and Scheduled to Solar within 1000 ms, any other change of mode within 1000 ms but at most once per 10000 ms, a limit or schedule change within 30000 ms.

#### Scenario: Limit restored after restart
- **WHEN** the user sets a permanent limit of 10000 mA, 30000 ms pass, and Nova restarts
- **THEN** the charger starts with a permanent limit of 10000 mA

#### Scenario: Mode stored promptly
- **WHEN** the user sets mode Off, even right after other mode changes, with at least its 24 hot read cache lines available to storage, and Nova loses power 1500 ms later
- **THEN** Nova restarts in mode Off

#### Scenario: Automation tracking a limit
- **WHEN** the permanent limit changes every 1000 ms for 600000 ms
- **THEN** at most 21 user record writes happen and the last holds the latest value

#### Scenario: Mode toggling flood
- **WHEN** the mode alternates between Off and Normal every 100 ms for 60000 ms, then stays Off
- **THEN** at most 15 user record writes happen, and the stored mode is Off 1000 ms after the last change

#### Scenario: Change survives a dropped event
- **WHEN** the event queue overflows after the user selects mode Off
- **THEN** mode Off is still stored, because storage compares values

#### Scenario: Solar right after Normal
- **WHEN** the user sets mode Normal, then mode Solar 3 s later, and Nova restarts 1500 ms after that
- **THEN** Nova starts in mode Solar and does not charge from the grid in mode Normal

#### Scenario: Solar right after Scheduled
- **WHEN** mode Scheduled was stored 2 s ago, in a slot, the user sets mode Solar, and power is lost 1500 ms later
- **THEN** Nova starts in mode Solar and buys nothing in the slot

#### Scenario: Scheduled right after Solar
- **WHEN** mode Solar was stored 2 s ago, the user sets mode Scheduled, and power is lost 1500 ms later
- **THEN** Nova starts in mode Solar; without the power cut, mode Scheduled is stored 10000 ms after mode Solar was

#### Scenario: Flood of all modes
- **WHEN** the mode goes round Normal, Scheduled, Solar and Off, one change every 100 ms for 60000 ms, then stays Off
- **THEN** at most 29 user record writes happen, and the stored mode is Off 1000 ms after the last change

#### Scenario: Mode Solar restored
- **WHEN** the user sets mode Solar and Nova restarts 1500 ms later
- **THEN** Nova starts in mode Solar

#### Scenario: Mode Scheduled restored
- **WHEN** the user sets mode Scheduled and Nova restarts 1500 ms later
- **THEN** Nova starts in mode Scheduled with the stored slots, and waits for the time

### Requirement: Storage latency when heap is low
While a store in flight compacts the storage with fewer than its 24 hot read cache lines because free heap is low, a change of mode SHALL be stored within 5000 ms of the change (to a mode other than Off, or at the end of the Normal floor, whichever is later), counted from the change and including any user store already in flight, a provisional bound until measured on the target (owner decision 2026-12-12). The failed-write retry and the other bounds keep their values.

#### Scenario: Off stored late when heap is low
- **WHEN** the user sets mode Off while a store that compacts the storage runs with fewer than 24 read cache lines, a store of mode Normal included
- **THEN** mode Off is stored within 5000 ms of the change

#### Scenario: Scheduled stored late when heap is low
- **WHEN** the user sets mode Scheduled more than 10000 ms after the last change of mode, while such a store runs
- **THEN** mode Scheduled is stored within 5000 ms of the change

### Requirement: A user record without a session limit keeps an older format
A user record with neither a session limit nor a schedule SHALL be written in a format that an image older than session limits reads. Until the running image is marked valid, a record SHALL be written in no newer format than the one it was read in, without the session limit when that format has no room for it, and the limit SHALL be stored once the image is marked valid.

#### Scenario: Unit that never used a session limit
- **WHEN** a unit with neither a session limit nor a schedule changes its mode and its limits, then goes back to an image older than session limits
- **THEN** that image reads its mode and limits

#### Scenario: Limit gone before going back
- **WHEN** a session limit was stored, has ended, there is no schedule, and the unit goes back to an image older than session limits
- **THEN** that image reads the mode and the limits

#### Scenario: Limit gone before the image mark
- **WHEN** an updated image reads a record with a session limit and no schedule, and the limit ends before that image is marked valid
- **THEN** the record is written without it, in the format that an image older than session limits reads, and the mark causes no write

#### Scenario: Off before the image mark
- **WHEN** a session limit is set and mode Off is chosen before the updated image is marked valid, and the unit then rolls back
- **THEN** the previous image starts in mode Off with the stored limits, and no warning about lost user settings

#### Scenario: Limit in force when going back
- **WHEN** a session limit is stored in the new format and the installer installs an image older than session limits
- **THEN** that image starts in mode Off at 6000 mA with the warning about lost user settings

## RENAMED Requirements

- FROM: `### Requirement: The user record changes format only for a session limit`
- TO: `### Requirement: A user record without a session limit keeps an older format`
