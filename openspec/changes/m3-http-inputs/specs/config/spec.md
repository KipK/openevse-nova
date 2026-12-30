# config Delta Specification

## MODIFIED Requirements

### Requirement: Factory reset erases in a safe order
A factory reset SHALL store mode Off, then erase session history, energy meter, installer, user, system, MQTT, vehicle, RFID, input token, access-point password and credentials records in order, retrying until successful (at most 3 attempts for history), then restart Nova. An interrupted reset SHALL never leave a unit commissioned and unclaimed, nor charge once mode Off is stored. User commands SHALL be refused meanwhile, and a step that keeps failing SHALL be reported.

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

### Requirement: MQTT connection and measurement settings do not overwrite each other
The MQTT settings SHALL have two parts, stored together: the connection (enabled, host, port, protocol, client id, user, password, base topic, the "Home Assistant" and "accept commands" options) and the measurements (the HTTP selections, topics including the dynamic power limit, and the retained-values option). A store of one part SHALL keep the other part exactly as stored. A store of either part SHALL be a change of the MQTT settings.

#### Scenario: Connection stored
- **WHEN** six topics and "use retained values" on are stored, and the installer stores another broker host
- **THEN** after a restart the six topics are unchanged, each under its own measurement, and "use retained values" is still on

#### Scenario: Measurements stored
- **WHEN** a broker with a password is stored and the installer stores another grid power topic
- **THEN** after a restart the host, the user, the password and the base topic are unchanged, and Nova subscribes to the new topic

#### Scenario: Measurements stored before any connection
- **WHEN** a fresh unit has no MQTT record and the installer stores a grid power topic
- **THEN** the topic is kept, the connection settings read as their defaults, and MQTT stays disabled

#### Scenario: Power cut during a store
- **WHEN** power is lost while one part is being stored
- **THEN** after the restart both parts read as before the store, or both read as after it

#### Scenario: Two stores at once
- **WHEN** a store of one part is running and a store of the other part is requested
- **THEN** the second is refused as busy, and nothing of it is stored

### Requirement: The vehicle topics have their own record
The four vehicle topics, HTTP selections and the unit of the range SHALL be stored in a record of their own. An absent or unreadable record SHALL read as no vehicle source, in km, and SHALL change no other setting. A store SHALL be kept across restarts and updates.

#### Scenario: Longest topics
- **WHEN** four vehicle topics of 52 bytes are stored and Nova restarts
- **THEN** they are read back unchanged

#### Scenario: Unreadable record
- **WHEN** Nova starts with an unreadable vehicle record
- **THEN** no vehicle topic is set, and MQTT, the limits and the charge work as before

#### Scenario: Power cut
- **WHEN** power is lost during a store of the vehicle topics
- **THEN** after the restart the old or the new topics are read, never a mix

## ADDED Requirements

### Requirement: Source choices survive upgrades
The source selection SHALL be a fixed part of each new measurement and vehicle record version, stored atomically with the corresponding topics. Earlier records SHALL select MQTT for nonempty topics and no source otherwise. A missing or unreadable record SHALL enable no HTTP input of its group. No settings rewrite SHALL occur on boot or confirmation alone.

#### Scenario: An existing installation
- **WHEN** a unit with all eight topics stored and four vehicle topics upgrades
- **THEN** all topics, units and options remain unchanged and no HTTP input is enabled

#### Scenario: Interrupted switch
- **WHEN** power fails during a change from a grid power topic to HTTP
- **THEN** on reboot the complete old or new selection applies, no previous reading survives and both sources can never be active together

#### Scenario: Damaged choices
- **WHEN** a stored measurement record encodes a topic and HTTP for one input, or unknown source bits
- **THEN** the record is unreadable, the MQTT configuration warning applies and required missing inputs trigger fallback

### Requirement: Token changes are stored before they count
A successful response to an issue or a revocation SHALL follow durable commit. A failed replacement with the old record intact SHALL preserve the previous authorization. A revocation SHALL refuse the token at once, even when its store fails. A store that cannot be read back SHALL be reported as failed. An unreadable verifier SHALL NOT block the mark of a new image, and the status SHALL then read not configured. A revocation without a stored record SHALL write nothing.

#### Scenario: Failed replacement
- **WHEN** the write of a new verifier fails and the old record is intact
- **THEN** the answer is an error without a secret, and the old token still works

#### Scenario: Revocation that cannot be stored
- **WHEN** the installer revokes the token while the storage is read-only
- **THEN** the answer is 503 `storage_error`, the token is refused at once and until the next restart, and the status still reads configured

#### Scenario: Store that cannot be read back
- **WHEN** the storage becomes read-only during the store of a new verifier
- **THEN** the answer is 503 `storage_error` without a secret, and no token is accepted until the next restart

#### Scenario: Update with a damaged verifier
- **WHEN** a new image starts with an unreadable verifier
- **THEN** the image is marked valid like any other, no report is accepted and the status reads not configured

### Requirement: The verifier has its own record
Only a verifier SHALL be persisted in a separate record. An absent, corrupt, regressed or unknown record SHALL disable input authorization without changing PIN access, unless the damage makes the whole storage unreadable (`config-storage`). No older secret SHALL regain access after a completed revocation or replacement, through a power cut or a single flipped bit.

#### Scenario: Damage after rotation
- **WHEN** the data of the current verifier, the last item written, becomes unreadable after replacement and an older one remains on flash
- **THEN** neither secret works and the installer can still log in

#### Scenario: Power loss at rotation
- **WHEN** power fails during replacement
- **THEN** only the previous or the new complete verifier can apply at boot, never both

#### Scenario: Unconfirmed image
- **WHEN** the running update has yet to be confirmed
- **THEN** source edits and token mutations are refused as `image_not_confirmed` and no new record kind, version or tombstone is introduced before possible rollback
