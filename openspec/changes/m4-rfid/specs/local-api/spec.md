## ADDED Requirements

### Requirement: Access management
Under `/api/v1/installer/rfid`, GET SHALL return `required`, `remote_start`, reader status, record health, enrollment status and badge names. PUT SHALL set both flags. Free access SHALL clear remote start. POST to `/remove` SHALL remove by name. Enabling protection SHALL require a working reader and a badge. Removing the last badge while required SHALL be refused. Explicitly storing both flags off SHALL clear a damaged record.

#### Scenario: Missing prerequisites
- **WHEN** the installer tries to enable protection without a reader or without any badge, or removes the last required badge
- **THEN** Nova answers 409 and keeps the previous settings

#### Scenario: Recovery
- **WHEN** the reader fails and the installer sets both flags off
- **THEN** access becomes free once stored and a readable list is preserved

### Requirement: A private enrollment attempt
Under `/api/v1/installer/rfid`, POST to `/scan` SHALL start enrollment and return a private handle. POST to `/save` SHALL take that handle and a name, and POST to `/cancel` the handle alone. Only the starting session with that handle SHALL be able to finish the attempt. GET SHALL never return the handle. Invalid names SHALL give 400 and conflicts 409. An unconfirmed image SHALL refuse stores with 409 `image_not_confirmed`.

#### Scenario: Add one
- **WHEN** the page starts a scan, sees a new badge reported by GET and submits its handle and a valid unique name in time
- **THEN** the name appears once after storage and the handle expires

#### Scenario: Late or competing write
- **WHEN** a second page starts a scan during enrollment, or a stale handle or duplicate name is submitted
- **THEN** Nova answers 409 and stores nothing

### Requirement: Public access status
`GET /api/v1/state` SHALL report `rfid` as `off`, `waiting`, `granted`, `reader_error` or `settings_error`, and `remote_start` as a boolean. A refused unknown badge SHALL set `badge_unknown` for 5 s. The gate SHALL be `rfid` wherever closed gates are listed. HTTP and MQTT SHALL keep the existing Resume command and refusal codes.

#### Scenario: Unknown badge
- **WHEN** a stranger presents a badge outside enrollment while the car needs permission
- **THEN** the state shows `waiting` and `badge_unknown` is true for 5 s without exposing the number

#### Scenario: Anonymous Resume
- **WHEN** an anonymous client posts to `/api/v1/commands/resume` with only RFID closed and remote start off
- **THEN** Nova answers 409 `gate_closed` with `rfid` and keeps the gate closed

#### Scenario: Explicit opt-in
- **WHEN** remote start is enabled and an anonymous LAN client resumes a connected vehicle with no other impediment
- **THEN** the response is 200 and state shows `granted` without identifying anyone
