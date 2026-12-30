# Spec Delta

## ADDED Requirements

### Requirement: The overrun signal is stored with the measurement sources
The topic of the overrun signal, its HTTP selection and the overrun delay SHALL be stored in the MQTT record, in a fixed part of a new version, so that the delay is never kept without the source. The defaults SHALL be no source and 15 s. The delay SHALL be 10 to 60 s, and the topic SHALL follow the rules of the measurement topics. A topic and the HTTP selection SHALL never both be set. A record without them SHALL read with the defaults, and the update SHALL write no record.

#### Scenario: Update of an existing unit
- **WHEN** a unit with eight measurement topics and connection settings stored is updated
- **THEN** every setting is unchanged, the overrun signal has no source, the delay is 15 s and no record is written

#### Scenario: Signal stored
- **WHEN** the installer stores a signal topic and a delay of 20 s, then Nova restarts
- **THEN** both are read back, and every other topic and connection setting is unchanged

#### Scenario: Signal never set
- **WHEN** the installer stores the measurements with no signal source and a delay of 15 s
- **THEN** the record keeps the format that it has without this input

#### Scenario: Power cut during the store
- **WHEN** power is lost while the signal topic is being stored
- **THEN** after the restart the old or the new settings are read whole

#### Scenario: Before the image mark
- **WHEN** a signal source is submitted before the running image is marked valid
- **THEN** it is refused as image not confirmed and nothing is stored

#### Scenario: Topic and HTTP both chosen
- **WHEN** the installer submits a signal topic and `grid_overrun` in the HTTP inputs, or a stored record holds both
- **THEN** the submission is refused naming `http_inputs` and nothing is stored, and the record is treated like any other MQTT record that breaks a rule
