# Spec Delta

## ADDED Requirements

### Requirement: Installer measurements resource reports topics and readings
With an installer session, `GET /api/v1/installer/measurements` SHALL return the topic of each measurement (empty when not set), `use_retained`, `mqtt_state` (the connection state of the MQTT resource) and, in `readings`, per measurement the latest reading (`value_milli` or `error`, with `age_ms` and `retained`), or null when nothing arrived since the start or the last change of the MQTT settings. Without an installer session the request SHALL be refused.

#### Scenario: Reading shown with its age
- **WHEN** the L1 reading is 12000, received 3000 ms ago from a live message
- **THEN** the readings hold, for L1, `value_milli` 12000, `age_ms` 3000 and `retained` false

#### Scenario: Retained reading marked
- **WHEN** the L1 reading was stored from a retained message 3000 ms ago
- **THEN** the readings hold, for L1, `retained` true and `age_ms` 3000, and `use_retained` is true

#### Scenario: Dynamic power limit reading
- **WHEN** the dynamic power limit reading is a retained 4000000, received 5000 ms ago
- **THEN** the readings hold, for the dynamic power limit, `value_milli` 4000000, `age_ms` 5000 and `retained` true

#### Scenario: Measurements during an upload
- **WHEN** an installer session reads the measurements while a firmware upload runs, 20000 ms after the last L1 message
- **THEN** `mqtt_state` is `yielded` and the L1 reading has an `age_ms` of at least 20000

#### Scenario: Measurements without an installer session
- **WHEN** a client without an installer session reads or writes the measurements resource
- **THEN** the request is refused like the other installer routes, no topic is returned and nothing is stored

### Requirement: Installer measurements resource stores topics
With an installer session, `PUT /api/v1/installer/measurements` SHALL validate and store the topics and `use_retained` in one write, apply them without a restart, and answer the resource as stored. An empty topic SHALL clear it. An absent dynamic power limit topic SHALL keep the stored one, and an absent `use_retained` SHALL store false.

#### Scenario: Topic stored
- **WHEN** an installer session PUTs a new grid power topic
- **THEN** the response is 200 with that topic and every reading null, and the MQTT connection settings are unchanged

#### Scenario: Invalid topic
- **WHEN** an installer session PUTs an L1 topic containing `#`
- **THEN** the response is 422 `invalid_field` naming `grid_current_l1_topic`, and nothing is stored

#### Scenario: Topic omitted in a PUT
- **WHEN** a dynamic power limit topic is stored and an installer session PUTs measurements without that field
- **THEN** the stored dynamic power limit topic is unchanged, so a client that does not know the field never lifts a lowered limit

#### Scenario: Retained option omitted
- **WHEN** `use_retained` is stored true and an installer session PUTs measurements without a `use_retained` field
- **THEN** `use_retained` is stored false

#### Scenario: Measurements before the image mark
- **WHEN** an installer session PUTs measurements before the running image is marked valid
- **THEN** the response is 409 `image_not_confirmed` and nothing is stored

#### Scenario: Write failed
- **WHEN** the write of the settings fails
- **THEN** the response is the storage error, and the running topics and readings are unchanged

### Requirement: Installer MQTT resource reports the connection settings and status
With an installer session, `GET /api/v1/installer/mqtt` SHALL return the stored MQTT connection settings, including the `protocol` (`5` or `3.1.1`), with the password reported only as `password_set`, and a `status` with the connection state, the last error and the dropped counts. It SHALL hold no measurement topic, no `use_retained` and no reading. Without an installer session the request SHALL be refused.

#### Scenario: Read with a password stored
- **WHEN** an installer session reads the MQTT resource with a password stored
- **THEN** the answer holds `password_set` true and no password bytes

#### Scenario: No installer session
- **WHEN** a client without an installer session reads the MQTT resource
- **THEN** the request is refused like the other installer routes and nothing about the settings is returned

### Requirement: Installer MQTT resource stores the connection settings
With an installer session, `PUT /api/v1/installer/mqtt` SHALL validate and store the connection settings in one write and apply them without a restart. When the `password` field is absent, the stored password SHALL be kept; a string SHALL replace it, and an empty string SHALL clear it. A measurement topic or `use_retained` in the request SHALL be refused as an invalid body. No response SHALL contain the password.

#### Scenario: Password kept
- **WHEN** an installer session PUTs settings with another host and no `password` field
- **THEN** the stored password is unchanged and the response contains no password

#### Scenario: Kept password without a user
- **WHEN** a password is stored and an installer session PUTs settings with `user` empty and no `password` field
- **THEN** the response is 422 `invalid_field` naming `password`, and nothing is stored; clearing the user requires `"password": ""`

#### Scenario: Topics sent to the MQTT resource
- **WHEN** an installer session PUTs the MQTT resource with a `grid_power_topic` field
- **THEN** the response is 400 `invalid_body`, and nothing is stored

#### Scenario: Base topic above a stored topic
- **WHEN** the grid power topic `home/meter/power` is stored and an installer session PUTs the base topic `home/meter`
- **THEN** the response is 422 `invalid_field` naming `base_topic`, and nothing is stored

#### Scenario: Before the image mark
- **WHEN** an installer session PUTs MQTT settings before the running image is marked valid
- **THEN** the response is 409 `image_not_confirmed` and nothing is stored

## MODIFIED Requirements

### Requirement: MQTT status names its connection state and last error
The `status` of the installer MQTT resource SHALL give the connection state as one of `disabled`, `waiting_network`, `connecting`, `connected`, `backoff` or `yielded` (a firmware upload ended the session), and the last error as one of `dns`, `tcp`, `timeout`, `refused_auth`, `refused`, `protocol` or `no_memory`.

#### Scenario: Status during an upload
- **WHEN** an installer session reads the MQTT resource while a firmware upload runs
- **THEN** the connection state is `yielded`

## REMOVED Requirements

### Requirement: Installer MQTT resource reports settings and status
**Reason**: The topics, `use_retained` and the readings leave this resource.
**Migration**: "Installer MQTT resource reports the connection settings and status" keeps the rest; "Installer measurements resource reports topics and readings" takes what left.

### Requirement: Installer MQTT resource stores settings
**Reason**: The topics and `use_retained` leave this resource.
**Migration**: "Installer MQTT resource stores the connection settings" keeps the rest; "Installer measurements resource stores topics" takes what left.

### Requirement: Installer MQTT resource reports the dynamic power limit
**Reason**: The dynamic power limit is a measurement; its topic and reading are in the measurements resource with the others.
**Migration**: Read and write `grid_power_limit_topic` and its reading at `/api/v1/installer/measurements`. API v1 is unpublished, so `api_version` does not change.
