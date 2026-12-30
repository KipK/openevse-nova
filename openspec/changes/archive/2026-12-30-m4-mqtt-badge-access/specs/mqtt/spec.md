# mqtt Delta Specification

## ADDED Requirements

### Requirement: Topics of the access by badge
Nova SHALL publish `rfid` and `remote_start` only while a badge is required, with the values of the HTTP state document: `rfid` its code, `remote_start` `ON` or `OFF`. No topic SHALL hold a badge number or name.

#### Scenario: Start without a badge allowed
- **WHEN** a badge is required, the installer allowed a remote start and a connected car waits for a badge
- **THEN** `rfid` publishes `waiting` and `remote_start` publishes `ON`

#### Scenario: Reader failed
- **WHEN** a badge is required, no permission is given and the reader does not answer
- **THEN** `rfid` publishes `reader_error`

#### Scenario: Free access
- **WHEN** no badge is required
- **THEN** neither topic is published
