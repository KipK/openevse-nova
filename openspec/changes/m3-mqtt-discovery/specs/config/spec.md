# Spec Delta

## MODIFIED Requirements

### Requirement: MQTT connection and measurement settings do not overwrite each other
The MQTT settings SHALL have two parts, stored together: the connection (enabled, host, port, protocol, client id, user, password, base topic, the "Home Assistant" and "accept commands" options) and the measurements (the topics, the dynamic power limit included, and the retained-values option). A store of one part SHALL keep the other part exactly as stored. A store of either part SHALL be a change of the MQTT settings.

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

### Requirement: MQTT settings apply without a restart once stored
A change of MQTT settings SHALL take effect only after its record was written successfully, without a restart. A failed write SHALL leave running and stored settings unchanged and SHALL be reported. Before the running image is marked valid, a change SHALL be refused and never queued. Messages received on a measurement topic SHALL never cause a record write.

#### Scenario: Broker changed
- **WHEN** the installer stores another broker host while connected
- **THEN** the session to the old broker ends and Nova connects to the new one, without a restart

#### Scenario: Store fails
- **WHEN** the MQTT record write fails
- **THEN** the session continues with the previous settings and a storage error is reported

#### Scenario: Before the image mark
- **WHEN** MQTT settings are submitted before the running image is marked valid
- **THEN** they are refused as image not confirmed, and nothing is stored or queued

### Requirement: MQTT texts that do not fit together are refused as such
When every MQTT setting is valid but the whole record would be longer than its limit, the store SHALL be refused with an error of its own that gives the number of bytes to remove, for either part, before anything is stored.

#### Scenario: Everything at its longest
- **WHEN** all connection texts are at their longest and eight topics of 52 bytes are submitted
- **THEN** the store is refused as too long by 98 bytes, and the settings in force are unchanged

#### Scenario: Usual lengths
- **WHEN** host, client id, user, password and base topic take 117 bytes together
- **THEN** eight topics of 52 bytes are stored

## ADDED Requirements

### Requirement: The MQTT record holds the Home Assistant and command options
The MQTT record SHALL hold the options "Home Assistant" and "accept commands". A record stored before these options SHALL read with both off and no warning.

#### Scenario: Record from before the options
- **WHEN** a unit with an MQTT record of version 1, 2, 3 or 4 is updated
- **THEN** both options are off, and every topic and connection setting is unchanged

#### Scenario: Options kept
- **WHEN** the installer turns both options on and Nova restarts
- **THEN** both are on, and every topic and connection setting is unchanged

### Requirement: An update keeps the MQTT settings
A record stored by an earlier image SHALL read with every topic under its own measurement and every connection setting as stored, and the update SHALL write no record.

#### Scenario: Update with topics stored
- **WHEN** a unit with an MQTT record of version 1, 2, 3 or 4 is updated
- **THEN** every topic of that record is under its own measurement, load shedding keeps its inputs, no record is written by the update, and no warning is exposed

### Requirement: The solar topics are stored in the MQTT record
The topics of battery power and solar power for the car SHALL be stored with the other measurement topics in the MQTT record. A record stored before these topics SHALL read with both unset and no warning.

#### Scenario: Battery power topic stored
- **WHEN** the installer stores a battery power topic and Nova restarts
- **THEN** every topic is under its own measurement, and the broker settings are unchanged

### Requirement: The base topic stays out of the topics of others
A store of the connection settings whose base topic is `homeassistant`, is under it, or ends with the level `set`, SHALL be refused as an invalid base topic. A record that already holds such a base topic SHALL still be read as stored.

#### Scenario: Base topic refused
- **WHEN** the installer stores the base topic `homeassistant`
- **THEN** the store is refused, naming the base topic, and nothing is stored

#### Scenario: Base topic among the commands of another charger
- **WHEN** the installer stores the base topic `nova/set`
- **THEN** the store is refused, naming the base topic, and nothing is stored

#### Scenario: Stored before this rule
- **WHEN** a unit whose stored base topic is `homeassistant/nova` is updated
- **THEN** MQTT connects with that base topic and no warning is exposed

## REMOVED Requirements

### Requirement: An update or a rollback keeps the MQTT settings
**Reason**: Going back by hand to an older image is no longer supported (owner, 2026-12-25: no firmware is published).
**Migration**: None. "An update keeps the MQTT settings" keeps the part about updates.

### Requirement: The solar topics extend the MQTT record only when used
**Reason**: Same decision: the record no longer has to stay readable by the previous image.
**Migration**: None. "The solar topics are stored in the MQTT record" keeps the rest.
