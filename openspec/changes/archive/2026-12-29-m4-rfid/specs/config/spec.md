## MODIFIED Requirements

### Requirement: Factory reset erases in a safe order
A factory reset SHALL store mode Off, then erase the session history, then the energy meter, installer, user, system, MQTT, vehicle, RFID, access-point password and credentials records in that order, retrying a failed step until it succeeds (the history: 3 times at most), then restart Nova. An interrupted reset SHALL never leave a unit commissioned and unclaimed, nor charge once mode Off is stored. User commands SHALL be refused meanwhile, and a step that keeps failing SHALL be reported.

#### Scenario: Reset interrupted after mode Off is stored
- **WHEN** power is lost after the Off user record is stored and before the installer record is erased
- **THEN** after restart the unit is commissioned and claimed, in mode Off, and no charge is requested

#### Scenario: Reset step keeps failing
- **WHEN** the store of mode Off or the erase of a record fails 3 times in a row during a factory reset
- **THEN** the warning "reset stalled" is exposed, the step is retried every 1000 ms, and no later step runs before it succeeds

#### Scenario: Reset interrupted after the installer record
- **WHEN** power is lost after the installer record is erased and before the credentials record is erased
- **THEN** after restart the gate is closed, the PIN is still required, and no claim is possible

#### Scenario: Reset completed
- **WHEN** a factory reset completes
- **THEN** no record exists, the unit is unclaimed, the energy meter reads 0 Wh, MQTT is disabled, no vehicle topic is set, and no charge is requested until commissioning

#### Scenario: Meter erased by the reset
- **WHEN** a factory reset completes on a unit whose meter held 1235000 Wh
- **THEN** after the restart the total energy is 0 Wh and the warning `energy_meter_unreadable` is not exposed

#### Scenario: MQTT password erased by the reset
- **WHEN** a factory reset completes on a unit with an MQTT password stored
- **THEN** after the restart `password_set` is false and no MQTT connection is attempted

#### Scenario: History that cannot be erased
- **WHEN** the erase of a history sector fails 3 times in a row during a factory reset
- **THEN** the reset goes on with the next step, and the warning "reset stalled" is not exposed

#### Scenario: Badges erased
- **WHEN** a factory reset finishes after badges and remote start were set
- **THEN** the list is empty, both options are off and commissioning is still required

## ADDED Requirements

### Requirement: Access and badges are stored together
Nova SHALL store required access, remote start and up to 16 badges in one fixed RFID record. Each badge SHALL have a distinct number of 4, 7 or 10 bytes including leading zeros and a distinct nonblank name of 1 to 20 UTF-8 bytes without control characters. Changes SHALL apply only after a successful store. A tap for charging SHALL write no RFID record.

#### Scenario: Full list
- **WHEN** 16 badges with 10-byte numbers and 20-byte names are stored and Nova restarts
- **THEN** all remain usable and a seventeenth is refused

#### Scenario: Exact match
- **WHEN** a number shares its first 4 bytes with a stored 7-byte number but has only 4 bytes
- **THEN** it does not match that badge

#### Scenario: Failed removal
- **WHEN** storage fails while deleting a badge
- **THEN** the page reports failure and the original list stays in force

### Requirement: First use and damaged settings
An absent record SHALL mean both options off and an empty list. An unreadable record SHALL block access, disable remote start and report an error until the installer explicitly resets access. It SHALL NOT keep an image from being confirmed. Before image confirmation Nova SHALL refuse RFID changes and create no RFID item, even through another store or reset.

#### Scenario: Older installation
- **WHEN** a charger without an RFID record starts without a reader
- **THEN** charging is unchanged and no RFID warning is raised

#### Scenario: Corruption
- **WHEN** the newest RFID record fails its integrity check
- **THEN** no older list is used and access stays blocked until explicitly reset

#### Scenario: Trial boot
- **WHEN** a user stores Off on a trial image upgrading from a version without RFID and that image rolls back
- **THEN** the old image reads Off and finds no new RFID item
