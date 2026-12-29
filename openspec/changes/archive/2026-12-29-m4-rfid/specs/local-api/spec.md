## ADDED Requirements

### Requirement: Access management
Under `/api/v1/installer/rfid`, GET SHALL return `required`, `remote_start`, reader status, record health, enrollment status and badge names. PUT SHALL set both flags. Free access SHALL clear remote start. POST to `/remove` SHALL remove by name. Enabling protection SHALL require a working reader and a badge. Removing the last badge while required SHALL be refused. Explicitly storing both flags off SHALL clear a damaged record.

#### Scenario: Missing prerequisites
- **WHEN** the installer tries to enable protection without a reader or without any badge, or removes the last required badge
- **THEN** Nova answers 409 and keeps the previous settings

#### Scenario: Recovery
- **WHEN** the reader fails and the installer sets both flags off
- **THEN** access becomes free once stored and a readable list is preserved

### Requirement: Adding a badge over the API
Under `/api/v1/installer/rfid`, POST to `/scan` with a name SHALL start one wait for a badge and POST to `/cancel` SHALL end it. GET SHALL report the wait, its seconds left and its last result: added, already known, expired, cancelled or failed. An invalid name SHALL give 400. A used name, a full list, a failed reader or a running wait SHALL give 409. An unconfirmed image SHALL refuse stores with 409 `image_not_confirmed`.

#### Scenario: Add one
- **WHEN** the page posts a valid unused name and a new badge is presented in time
- **THEN** GET reports it added and lists the name once, without its number

#### Scenario: Competing wait
- **WHEN** a second page posts a name while a wait runs, or a page posts a name already in the list
- **THEN** Nova answers 409 and stores nothing

#### Scenario: Store that fails
- **WHEN** a new badge is presented and its store fails
- **THEN** GET reports the addition as failed and the list is unchanged

### Requirement: Public access status
`GET /api/v1/state` SHALL report `rfid` as `off`, `waiting`, `granted`, `unknown_badge`, `reader_error` or `settings_error`, and `remote_start` as a boolean. `reader_error` SHALL appear only without a permission. A refused unknown badge SHALL replace `waiting` by `unknown_badge` for 5 s. The gate SHALL be `rfid` wherever closed gates are listed. HTTP and MQTT SHALL keep the existing Resume command and refusal codes.

#### Scenario: Unknown badge
- **WHEN** a stranger presents a badge outside enrollment while the car needs permission
- **THEN** the state shows `unknown_badge` for 5 s, then `waiting`, without exposing the number

#### Scenario: Anonymous Resume
- **WHEN** an anonymous client posts to `/api/v1/commands/resume` with only RFID closed and remote start off
- **THEN** Nova answers 409 `gate_closed` with `rfid` and keeps the gate closed

#### Scenario: Explicit opt-in
- **WHEN** remote start is enabled and an anonymous LAN client resumes a connected vehicle with no other impediment
- **THEN** the response is 200 and state shows `granted` without identifying anyone
