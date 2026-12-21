# Spec Delta

## ADDED Requirements

### Requirement: Installer MQTT resource reports settings and status
With an installer session, `GET /api/v1/installer/mqtt` SHALL return the stored MQTT settings, including the `protocol` (`5` or `3.1.1`) and `use_retained`, with the password reported only as `password_set`, and a `status` with the connection state, the last error, the dropped counts and per quantity the latest reading (`value_milli` or `error`, with `age_ms` and `retained`). Without an installer session the request SHALL be refused.

#### Scenario: Read with a password stored
- **WHEN** an installer session reads the MQTT resource with a password stored
- **THEN** the answer holds `password_set` true and no password bytes

#### Scenario: Reading shown with its age
- **WHEN** the L1 reading is 12000, received 3000 ms ago from a live message
- **THEN** the status holds, for L1, `value_milli` 12000, `age_ms` 3000 and `retained` false

#### Scenario: Retained reading marked
- **WHEN** the L1 reading was stored from a retained message 3000 ms ago
- **THEN** the status holds, for L1, `retained` true and `age_ms` 3000, and the settings hold `use_retained` true

#### Scenario: No installer session
- **WHEN** a client without an installer session reads the MQTT resource
- **THEN** the request is refused like the other installer routes and nothing about the settings is returned

### Requirement: MQTT status names its connection state and last error
The `status` of the installer MQTT resource SHALL give the connection state as one of `disabled`, `waiting_network`, `connecting`, `connected`, `backoff` or `yielded` (a firmware upload ended the session), and the last error as one of `dns`, `tcp`, `timeout`, `refused_auth`, `refused`, `protocol` or `no_memory`.

#### Scenario: Status during an upload
- **WHEN** an installer session reads the MQTT resource while a firmware upload runs, 20000 ms after the last L1 message
- **THEN** the connection state is `yielded` and the L1 reading has an `age_ms` of at least 20000

### Requirement: Installer MQTT resource stores settings
With an installer session, `PUT /api/v1/installer/mqtt` SHALL validate and store the settings in one write and apply them without a restart. When the `password` field is absent, the stored password SHALL be kept; a string SHALL replace it, and an empty string SHALL clear it. An absent `use_retained` SHALL store false. No response SHALL contain the password.

#### Scenario: Retained option omitted
- **WHEN** `use_retained` is stored true and an installer session PUTs settings without a `use_retained` field
- **THEN** `use_retained` is stored false

#### Scenario: Password kept
- **WHEN** an installer session PUTs settings with another host and no `password` field
- **THEN** the stored password is unchanged and the response contains no password

#### Scenario: Kept password without a user
- **WHEN** a password is stored and an installer session PUTs settings with `user` empty and no `password` field
- **THEN** the response is 422 `invalid_field` naming `password`, and nothing is stored; clearing the user requires `"password": ""`

#### Scenario: Invalid topic
- **WHEN** an installer session PUTs an L1 topic containing `#`
- **THEN** the response is 422 `invalid_field` naming the L1 topic, and nothing is stored

#### Scenario: Before the image mark
- **WHEN** an installer session PUTs MQTT settings before the running image is marked valid
- **THEN** the response is 409 `image_not_confirmed` and nothing is stored
