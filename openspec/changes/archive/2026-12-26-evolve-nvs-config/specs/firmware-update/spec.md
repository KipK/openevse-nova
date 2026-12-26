# Spec Delta

## ADDED Requirements

### Requirement: An update over storage of an earlier format is not kept
A new image that starts over storage whose intact records are all of an earlier format SHALL NOT mark itself valid, SHALL write and erase no record, and SHALL leave the return to the previous image to the next restart.

#### Scenario: Update on a unit that was not converted
- **WHEN** a new image is installed over the air on a unit whose records are of an earlier format, and the unit restarts after more than 30 s
- **THEN** the image did not permit charging and was not marked valid, the records are unchanged, and the previous image starts

#### Scenario: Off on a unit that was not converted
- **WHEN** a user chooses mode Off while that image runs, and the unit restarts
- **THEN** the change was reported as not saved, and the previous image starts in the mode stored before the update

### Requirement: An unconfirmed image writes only what the previous image reads
Until the running image is marked valid, the firmware SHALL write a configuration record only of a kind and a format version that every image it may roll back to can read, and SHALL defer or refuse any other write. On writable storage, a change to mode Off SHALL never wait for the mark. The previous image SHALL ignore an option it does not know in such a record.

#### Scenario: Change during the first 30 s
- **WHEN** a user changes the permanent limit 5 s after a new image booted, before its mark, and the image rolls back after the write
- **THEN** the previous image reads the new limit

#### Scenario: Absent record of a new kind before the mark
- **WHEN** an unconfirmed image would create a record of a kind or version the previous image cannot read
- **THEN** that write waits until the image is marked valid or is refused, and a rollback before then finds no such record

#### Scenario: Off before the mark
- **WHEN** mode Off is chosen with a schedule and a session limit set, before the mark, and the image then rolls back
- **THEN** the previous image starts in mode Off with the schedule, the session limit and the stored limits, and no warning about lost user settings

## REMOVED Requirements

### Requirement: An unconfirmed image writes no new record format
**Reason**: It described several versions of a record, chosen by its content.
**Migration**: None. "An unconfirmed image writes only what the previous image reads" keeps the rest.
