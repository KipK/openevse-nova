# Spec Delta

## ADDED Requirements

### Requirement: MQTT settings are a record of their own
The MQTT settings SHALL be stored in their own record:
- enabled, broker host and port;
- the protocol, MQTT 5 or MQTT 3.1.1;
- client id and user;
- the password, as a secret;
- the base topic;
- the topics of grid power, of grid current on L1, L2 and L3, and of grid voltage;
- the retained-values option.

An absent record SHALL read as MQTT disabled, port 1883, protocol MQTT 5, client id `nova-<device id>` and base topic `nova/<device id>`, retained values off, with no warning.

#### Scenario: Fresh unit
- **WHEN** a unit starts without an MQTT record
- **THEN** MQTT is disabled and no warning is exposed

#### Scenario: Record stored before the retained option
- **WHEN** a unit starts with an MQTT record of version 1, which has no retained option
- **THEN** its settings apply with retained values not used, and no warning is exposed

#### Scenario: Record from a newer firmware
- **WHEN** a unit starts with an MQTT record of a version above the one it knows
- **THEN** the record is unreadable: MQTT is disabled and `mqtt_config_unreadable` is exposed

### Requirement: An unreadable MQTT record disables MQTT
An unreadable MQTT record SHALL read as an absent one, plus the warning `mqtt_config_unreadable` until a store succeeds. It SHALL NOT block the mark of a new image.

#### Scenario: Damaged record
- **WHEN** the MQTT record fails its integrity check at start
- **THEN** MQTT is disabled, `mqtt_config_unreadable` is exposed, and a new image can still be marked valid

### Requirement: MQTT connection settings are validated
Nova SHALL refuse MQTT settings that break any of these rules, naming the field and storing nothing:
- the host is 1–64 bytes, an IPv4 address or a DNS name, and is required when MQTT is enabled;
- the port is 1–65535;
- the protocol is `5` or `3.1.1`;
- the client id is 1–23 characters of letters, digits, `_` and `-`, or empty for the default;
- the user is at most 32 bytes, without a NUL byte;
- the password is at most 64 bytes, without a NUL byte, and only with a user.

#### Scenario: Password without user
- **WHEN** a password is submitted with an empty user
- **THEN** the settings are refused naming the password

#### Scenario: Local host name
- **WHEN** the installer submits `homeassistant.local` as the broker host
- **THEN** the settings are refused naming the host (mDNS resolution is out of v1), and nothing is stored

### Requirement: MQTT topics are validated
Nova SHALL refuse MQTT settings whose topics break any of these rules, naming the field and storing nothing:
- the base topic is 1–32 bytes;
- each measurement topic is at most 52 bytes, and empty means not subscribed;
- every topic is UTF-8 without NUL, `+` or `#`, does not start with `$`, and has no leading or trailing `/`;
- measurement topics are distinct and are not under the base topic.

#### Scenario: Wildcard topic
- **WHEN** the installer submits `zigbee2mqtt/+/rms_current` as the L1 topic
- **THEN** the settings are refused naming the L1 topic, and nothing is stored

#### Scenario: Same topic twice
- **WHEN** the L1 and L2 topics are the same
- **THEN** the settings are refused naming the L2 topic

### Requirement: MQTT settings apply without a restart once stored
A change of MQTT settings SHALL take effect only after its record was written successfully, without a restart. A failed write SHALL leave running and stored settings unchanged and SHALL be reported. Before the running image is marked valid, a change SHALL be refused and never queued. Messages received over MQTT SHALL never cause a record write.

#### Scenario: Broker changed
- **WHEN** the installer stores another broker host while connected
- **THEN** the session to the old broker ends and Nova connects to the new one, without a restart

#### Scenario: Store fails
- **WHEN** the MQTT record write fails
- **THEN** the session continues with the previous settings and a storage error is reported

#### Scenario: Before the image mark
- **WHEN** MQTT settings are submitted before the running image is marked valid
- **THEN** they are refused as image not confirmed, and nothing is stored or queued

### Requirement: Nothing of the MQTT kind is written before the image mark
Until the running image is marked valid, Nova SHALL write no item of the MQTT record kind while the record map holds none, including the empty items the record map writes to keep every record present and the erase of an absent MQTT record by a factory reset, so that the image it may roll back to never finds an item it does not know. After the mark, the first store SHALL give the MQTT kind its item like every other kind.

#### Scenario: Rollback after an interrupted trial boot
- **WHEN** a new image stores mode Off before it is marked, a collection of the map is cut by a power loss, and the bootloader rolls back to the previous image
- **THEN** the map holds no MQTT item, and the previous image reads every record it knows

#### Scenario: Factory reset before the mark
- **WHEN** a factory reset runs before the image mark on a unit that never stored MQTT settings
- **THEN** the reset completes and no MQTT item is written

#### Scenario: MQTT record already on flash before the mark
- **WHEN** the map holds an MQTT item from an earlier marked run, and a store or a factory reset runs before the mark
- **THEN** MQTT items are erased and poisoned like those of any record, and a damaged newest MQTT item never reads as an older version

#### Scenario: Power cut in the first collection after the mark
- **WHEN** the first store after the image mark collects a page before the MQTT kind has an item, and power is lost while the emptied page is being erased
- **THEN** after the restart every record reads as it did before the store or with that store, and the record map accepts writes

## MODIFIED Requirements

### Requirement: Factory reset erases in a safe order
A factory reset SHALL store mode Off, then erase the energy meter, installer, user, system, MQTT, access-point password and credentials records in that order, retrying a failed step until it succeeds, then restart Nova. An interrupted reset SHALL never leave a unit commissioned and unclaimed, nor charge once mode Off is stored. User commands SHALL be refused while it runs, and a step that keeps failing SHALL be reported.

#### Scenario: Reset interrupted after mode Off is stored
- **WHEN** power is lost after the Off user record is stored and before the installer record is erased
- **THEN** after restart the unit is commissioned and claimed, in mode Off, and no charge is requested

#### Scenario: Reset step keeps failing
- **WHEN** a step of a factory reset fails 3 times in a row
- **THEN** the warning "reset stalled" is exposed, the step is retried every 1000 ms, and no later step runs before it succeeds

#### Scenario: Reset interrupted after the installer record
- **WHEN** power is lost after the installer record is erased and before the credentials record is erased
- **THEN** after restart the gate is closed, the PIN is still required, and no claim is possible

#### Scenario: Reset completed
- **WHEN** a factory reset completes
- **THEN** no record exists, the unit is unclaimed, the energy meter reads 0 Wh, MQTT is disabled, and no charge is requested until commissioning

#### Scenario: Meter erased by the reset
- **WHEN** a factory reset completes on a unit whose meter held 1235000 Wh
- **THEN** after the restart the total energy is 0 Wh and the warning `energy_meter_unreadable` is not exposed

#### Scenario: MQTT password erased by the reset
- **WHEN** a factory reset completes on a unit with an MQTT password stored
- **THEN** after the restart `password_set` is false and no MQTT connection is attempted
