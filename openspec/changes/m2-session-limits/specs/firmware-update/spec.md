# Spec Delta

## MODIFIED Requirements

### Requirement: An unconfirmed image writes no new record format
Until the running image is marked valid, the firmware SHALL write a configuration record only in a kind and version that every image it may roll back to can read: an existing record in the version it was read in or in an older one of that set, an absent record only if its kind and version are in that set. It SHALL run no record format migration, and SHALL defer any other write until the mark.

#### Scenario: Change during the first 30 s
- **WHEN** a user changes the permanent limit 5 s after a new image booted, before its mark
- **THEN** the record is written in the format version read at boot, and the previous image reads it after a rollback

#### Scenario: Absent record of a new kind before the mark
- **WHEN** an unconfirmed image would create a record of a kind or version the previous image cannot read
- **THEN** that write waits until the image is marked valid, and a rollback before then finds no such record

#### Scenario: Older format before the mark
- **WHEN** an unconfirmed image reads a user record whose format is there only for a session limit, and that limit ends
- **THEN** the record is written in the older format that holds the rest, and the previous image reads it after a rollback
