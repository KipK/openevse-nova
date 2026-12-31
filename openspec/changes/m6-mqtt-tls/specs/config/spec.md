## ADDED Requirements

### Requirement: The encryption option is stored with the MQTT settings
The option SHALL be stored in the MQTT record, and SHALL read as off when the record does not hold it. An update SHALL leave the MQTT settings of a unit that does not use the option unchanged.

#### Scenario: Record of an earlier version
- **WHEN** Nova reads an MQTT record written before this option existed
- **THEN** every setting keeps its value and the option is off

### Requirement: The broker certificate survives power cuts and updates
The broker certificate SHALL be stored in the data partition, outside the area of the session history, and SHALL survive restarts and updates. A power cut during a store SHALL leave the previous certificate or the new one. A failed store SHALL leave the previous one in use and SHALL be reported. No write or erase SHALL touch another area of the flash.

#### Scenario: Power cut during a store
- **WHEN** power is cut at any flash operation while a second certificate is stored
- **THEN** after the restart Nova uses the first or the second one, whole

#### Scenario: History beside it
- **WHEN** a unit with 50 sessions stores, replaces and removes a certificate
- **THEN** the 50 sessions are unchanged

#### Scenario: Off during a store
- **WHEN** a user sets mode Off while a certificate is being written
- **THEN** the Off is stored within 1000 ms

### Requirement: An unreadable broker certificate stops the encrypted connection
When a certificate was stored and cannot be read, Nova SHALL show the warning `mqtt_certificate_unreadable` and SHALL NOT connect with the option on until a certificate is stored or removed. It SHALL NOT use the known authorities instead. The mark of a new image SHALL NOT be blocked.

#### Scenario: Damaged certificate
- **WHEN** the stored certificate fails its integrity check at start and the option is on
- **THEN** the warning is shown, no connection to the broker is made, and charging is unaffected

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
- **WHEN** a factory reset completes on a unit with a broker certificate stored
- **THEN** after the restart no certificate is stored and the encryption option is off
