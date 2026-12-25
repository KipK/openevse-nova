# Spec Delta

## MODIFIED Requirements

### Requirement: Installer MQTT resource reports the connection settings and status
With an installer session, `GET /api/v1/installer/mqtt` SHALL return the stored MQTT connection settings, including the `protocol` (`5` or `3.1.1`) and the options `home_assistant` and `accept_commands`, with the password reported only as `password_set`, and a `status` with the connection state, the last error and the dropped counts. It SHALL hold no measurement topic, no `use_retained` and no reading. Without an installer session the request SHALL be refused.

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

## ADDED Requirements

### Requirement: Omitted MQTT options keep their stored value
`PUT /api/v1/installer/mqtt` SHALL accept the optional booleans `home_assistant` and `accept_commands`, stored with the connection settings. When one is absent, its stored value SHALL be kept. `accept_commands` SHALL need no other option.

#### Scenario: Options omitted
- **WHEN** both options are on and a client PUTs the settings without them
- **THEN** both stay on

#### Scenario: Options stored
- **WHEN** an installer session PUTs `home_assistant` true and `accept_commands` false
- **THEN** the 200 answer holds these values, and Nova reconnects and publishes its announcements without the actions

#### Scenario: Commands without Home Assistant
- **WHEN** an installer session PUTs `home_assistant` false and `accept_commands` true
- **THEN** both are stored, commands are accepted, and nothing is announced to Home Assistant

### Requirement: MQTT status tells when commands are refused by the broker
The `status` of the installer MQTT resource SHALL hold `commands_refused`, true while a session is connected whose command topic the broker refused, or has not accepted within 10 s, and false otherwise.

#### Scenario: Access rules of the broker
- **WHEN** commands are accepted in the settings and the broker refuses the command topic
- **THEN** the status holds `state` `connected`, `last_error` `refused` and `commands_refused` true

#### Scenario: Rules corrected
- **WHEN** the broker accepts the command topic in the next session
- **THEN** `commands_refused` is false
