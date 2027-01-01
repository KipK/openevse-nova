## ADDED Requirements

### Requirement: The encryption option is stored with the MQTT settings
The option SHALL be stored in the MQTT record, and SHALL read as off when the record does not hold it. An update SHALL leave the MQTT settings of a unit that does not use the option unchanged.

#### Scenario: Record of an earlier version
- **WHEN** Nova reads an MQTT record written before this option existed
- **THEN** every setting keeps its value and the option is off

### Requirement: The broker certificate is kept in one sector
The broker certificate SHALL be stored in sector 30 of the data partition, counted from 0, and SHALL survive restarts and updates. Storing or removing it SHALL write or erase nothing else. A store that is cut or fails SHALL leave the former certificate, the new one or none, never a part of one; a failure SHALL be reported. Data that Nova did not write there SHALL count as no certificate. Each flash operation SHALL start only when no setting or mode save is due.

#### Scenario: Update
- **WHEN** a certificate is stored and Nova is updated
- **THEN** the new version uses the same certificate

#### Scenario: Power cut during a store
- **WHEN** power is cut at any flash operation while a second certificate is stored
- **THEN** after the restart Nova holds the first one, the second one, none, or a damaged one that opens no connection, and another one can be stored

#### Scenario: Data of another firmware
- **WHEN** the partition holds a file system of the upstream firmware
- **THEN** no certificate is stored, and a broker of a known authority is accepted

#### Scenario: History beside it
- **WHEN** a unit with 50 sessions stores, replaces and removes a certificate
- **THEN** the 50 sessions are unchanged

#### Scenario: Off during a store
- **WHEN** a user sets mode Off while a certificate is being written
- **THEN** the Off is stored within 1000 ms

### Requirement: A damaged broker certificate stops the encrypted connection
When the stored certificate cannot be read or fails its integrity check, Nova SHALL open no encrypted connection until another one is stored or it is removed, and SHALL show the error `tls_certificate`. It SHALL NOT use the known authorities instead. The mark of a new image SHALL NOT be blocked.

#### Scenario: Damaged certificate
- **WHEN** the stored certificate fails its integrity check and the option is on
- **THEN** the status shows `tls_certificate`, no connection to the broker is made, and charging is unaffected

## MODIFIED Requirements

### Requirement: Factory reset erases in a safe order
A factory reset SHALL store mode Off, then erase session history, broker certificate, energy meter, installer, user, system, MQTT, vehicle, RFID, input token, access-point password and credentials records in order, retrying until successful (at most 3 attempts for history and certificate), then restart Nova. Interrupted, it SHALL never leave a unit commissioned and unclaimed, nor charge once Off is stored. It SHALL refuse user commands meanwhile and report a step that keeps failing.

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
- **THEN** no record exists, the unit is unclaimed, the energy meter reads 0 Wh, MQTT is disabled, no input token or input source is set, and no charge is requested until commissioning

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

#### Scenario: Broker certificate erased
- **WHEN** a factory reset completes on a unit with a broker certificate stored, or starts while one is being stored
- **THEN** after the restart no certificate is stored and the encryption option is off
