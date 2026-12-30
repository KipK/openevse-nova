# home-assistant-discovery Delta Specification

## ADDED Requirements

### Requirement: Entities of the access by badge
Nova SHALL announce the sensor `rfid` and the binary sensor `remote_start` only while a badge is required.

#### Scenario: Badge required
- **WHEN** the installer requires a badge while Nova is connected
- **THEN** both entities appear within 30 s

#### Scenario: Access made free
- **WHEN** the installer makes access free while Nova is connected
- **THEN** within 30 s neither entity exists in Home Assistant
