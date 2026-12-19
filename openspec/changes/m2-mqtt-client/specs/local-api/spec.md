# Spec Delta

## ADDED Requirements

### Requirement: Installer MQTT resource reports settings and status
With an installer session, `GET /api/v1/installer/mqtt` SHALL return the stored MQTT settings, with the password reported only as `password_set`,, and a `status` with the connection state, the last error, the dropped counts and per quantity the latest reading (`value_milli` or `error`, with `age_ms`). The connection state SHALL be one of `disabled`, `waiting_network`, `connecting`, `connected` or `backoff`. Without an installer session the request SHALL be refused.

#### Scenario: Read with a password stored
- **WHEN** an installer session reads the MQTT resource with a password stored
- **THEN** the answer holds `password_set` true and no password bytes

#### Scenario: Reading shown with its age
- **WHEN** the L1 reading is 12000, received 3000 ms ago
- **THEN** the status holds, for L1, `value_milli` 12000 and `age_ms` 3000

#### Scenario: No installer session
- **WHEN** a client without an installer session reads the MQTT resource
- **THEN** the request is refused like the other installer routes and nothing about the settings is returned

### Requirement: Installer MQTT resource stores settings
With an installer session, `PUT /api/v1/installer/mqtt` SHALL validate and store the settings in one write and apply them without a restart. When the `password` field is absent, the stored password SHALL be kept; a string SHALL replace it, and an empty string SHALL clear it. No response SHALL contain the password.

#### Scenario: Password kept
- **WHEN** an installer session PUTs settings with another host and no `password` field
- **THEN** the stored password is unchanged and the response contains no password

#### Scenario: Invalid topic
- **WHEN** an installer session PUTs an L1 topic containing `#`
- **THEN** the response is 422 `invalid_field` naming the L1 topic, and nothing is stored

#### Scenario: Before the image mark
- **WHEN** an installer session PUTs MQTT settings before the running image is marked valid
- **THEN** the response is 409 `image_not_confirmed` and nothing is stored
