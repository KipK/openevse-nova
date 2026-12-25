# Spec Delta

## ADDED Requirements

### Requirement: The session limit is stored with the user settings
The session limit SHALL be part of the user record: its kind, its value, the session value it counts from, and whether it was reached. A change of it alone SHALL be stored like a limit-only change, within 30000 ms. It SHALL never delay or prevent a change to mode Off, and SHALL be stored as set while the installer maximum is 0 mA. A missing or unreadable user record SHALL yield no session limit.

#### Scenario: Limit stored
- **WHEN** a session limit of 10000 Wh is set and Nova restarts 31000 ms later
- **THEN** the limit is in force after the restart

#### Scenario: Off right after a limit
- **WHEN** a session limit is set and mode Off follows 100 ms later, with at least the 24 hot read cache lines available to storage
- **THEN** mode Off is stored within 1000 ms, with the limit in the same record

#### Scenario: Limit out of range in the record
- **WHEN** the stored record holds a session limit outside its range or of an unknown kind
- **THEN** the record is unreadable and Nova starts by the rules of "Unreadable or missing records fail safe"

### Requirement: A reached session limit is stored at once
A session limit that becomes reached SHALL be stored at once, and a planned restart SHALL wait for that write as for a change of mode.

#### Scenario: Restart right after the limit is reached
- **WHEN** a limit is reached and a planned restart that waited for the end of the charge follows 1000 ms later
- **THEN** the limit is stored as reached before the restart, and the charge does not start after it

### Requirement: The user record changes format only for a session limit
A user record without a session limit SHALL be written in a format that the image before this change reads. Until the running image is marked valid, a record SHALL be written in no newer format than the one it was read in, without the session limit when that format has no room for it, and the limit SHALL be stored once the image is marked valid.

#### Scenario: Unit that never used a session limit
- **WHEN** a unit without a session limit changes its mode and its limits, then goes back to the image before this change
- **THEN** that image reads its mode and limits

#### Scenario: Limit gone before going back
- **WHEN** a session limit was stored, has ended, and the unit goes back to the image before this change
- **THEN** that image reads the mode and the limits

#### Scenario: Limit gone before the image mark
- **WHEN** an updated image reads a record with a session limit, and the limit ends before that image is marked valid
- **THEN** the record is written without it, in the format that the image before this change reads, and the mark causes no write

#### Scenario: Off before the image mark
- **WHEN** a session limit is set and mode Off is chosen before the updated image is marked valid, and the unit then rolls back
- **THEN** the previous image starts in mode Off with the stored limits, and no warning about lost user settings

#### Scenario: Limit in force when going back
- **WHEN** a session limit is stored in the new format and the installer installs the image before this change
- **THEN** that image starts in mode Off at 6000 mA with the warning about lost user settings
