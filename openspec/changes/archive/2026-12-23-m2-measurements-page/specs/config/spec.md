# Spec Delta

## ADDED Requirements

### Requirement: MQTT connection and measurement settings do not overwrite each other
The MQTT settings SHALL have two parts, stored together: the connection (enabled, host, port, protocol, client id, user, password, base topic) and the measurements (the topics, the dynamic power limit included, and the retained-values option). A store of one part SHALL keep the other part exactly as stored. A store of either part SHALL be a change of the MQTT settings.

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

### Requirement: An update or a rollback keeps the MQTT settings
The separation of the two parts SHALL NOT change the stored MQTT record. A record stored by an earlier image SHALL read with every topic under its own measurement, and a record stored after this change SHALL be readable by the image before it.

#### Scenario: Update with topics stored
- **WHEN** a unit with an MQTT record of version 1, 2 or 3 is updated
- **THEN** every topic of that record is under its own measurement, load shedding keeps its inputs, no record is written by the update, and no warning is exposed

#### Scenario: Return to the previous image
- **WHEN** the installer stores new topics, then installs the image that preceded this change
- **THEN** that image reads the connection settings and every topic as stored

### Requirement: The base topic never covers a stored measurement topic
A change of the connection settings SHALL be refused, naming the base topic and storing nothing, when a stored measurement topic, the dynamic power limit included, would be under the new base topic.

#### Scenario: Base topic above a stored topic
- **WHEN** the grid power topic `home/meter/power` is stored and the installer submits the base topic `home/meter`
- **THEN** the settings are refused naming the base topic, and nothing is stored
