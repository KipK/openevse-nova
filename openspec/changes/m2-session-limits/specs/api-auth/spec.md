# Spec Delta

## MODIFIED Requirements

### Requirement: User-level access is open on the LAN
Reading state, info and events, and submitting the user charging commands (mode, limits, pause, resume), SHALL NOT require a credential. Installer resources SHALL require a valid installer session.

#### Scenario: User command without a token
- **WHEN** a same-origin client posts {"mode": "off"} without an Authorization header
- **THEN** the command is processed

#### Scenario: Installer resource without a token
- **WHEN** a client reads /api/v1/installer/limits without an Authorization header
- **THEN** the response is 401 with code "unauthorized"
