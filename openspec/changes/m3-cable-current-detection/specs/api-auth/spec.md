## MODIFIED Requirements

### Requirement: Installer controller commands need an installer grant
Persistent controller current, hardware maximum, heartbeat-acknowledge and cable detection commands SHALL be representable only as installer commands. Encoding one SHALL consume an unexpired grant that only the auth module can create, from a live installer session, valid for at most 10 s. No build option SHALL add them to normal commands.

#### Scenario: Expired grant
- **WHEN** an installer command is encoded with a grant whose expiry has passed
- **THEN** no frame is produced and an error is returned

#### Scenario: Normal commands
- **WHEN** the normal command type is inspected in any build configuration
- **THEN** it has no persistent current, hardware maximum or heartbeat-acknowledge variant, and cannot turn the cable detection on or off

#### Scenario: Grant outside a session
- **WHEN** a grant is requested with an expired or unknown token
- **THEN** none is issued

#### Scenario: Grant created elsewhere
- **WHEN** code in any workspace crate other than the auth module creates a grant
- **THEN** the build fails
