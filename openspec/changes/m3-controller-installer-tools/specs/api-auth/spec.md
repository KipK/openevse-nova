## ADDED Requirements

### Requirement: Installer commands come only from an installer request
No installer command SHALL be reachable from MQTT, the open API, the debug console or an automatic decision.

#### Scenario: From MQTT
- **WHEN** any message is received on any MQTT topic
- **THEN** no installer command is sent

#### Scenario: Session ended before the request
- **WHEN** the installer session has expired
- **THEN** the response is 401 and nothing is sent

## MODIFIED Requirements

### Requirement: Installer controller commands need an installer grant
Persistent controller current, hardware maximum, heartbeat-acknowledge, cable detection, service level, safety check, boot lock, current calibration, display type and fault counter commands SHALL be representable only as installer commands. Encoding one SHALL consume an unexpired grant that only the auth module can create, from a live installer session, valid for at most 10 s. No build option SHALL add them to normal commands.

#### Scenario: Expired grant
- **WHEN** an installer command is encoded with a grant whose expiry has passed
- **THEN** no frame is produced and an error is returned

#### Scenario: Normal commands
- **WHEN** the normal command type is inspected in any build configuration
- **THEN** it has no persistent current, hardware maximum or heartbeat-acknowledge variant, and cannot turn the cable detection, a safety check or the boot lock on or off

#### Scenario: Grant outside a session
- **WHEN** a grant is requested with an expired or unknown token
- **THEN** none is issued

#### Scenario: Grant created elsewhere
- **WHEN** code in any workspace crate other than the auth module creates a grant
- **THEN** the build fails
