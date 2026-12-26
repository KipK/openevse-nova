## ADDED Requirements

### Requirement: Controller settings need an installer grant
Every command that changes the service level, the GFCI self-test, the current calibration, the display type or the fault counters of the controller SHALL need an installer grant, as "Installer controller commands need an installer grant" says. None SHALL be reachable from MQTT, the open API or an automatic decision.

#### Scenario: From MQTT
- **WHEN** any message is received on any MQTT topic
- **THEN** no such command is sent

#### Scenario: Session ended before the request
- **WHEN** the installer session has expired
- **THEN** the response is 401 and nothing is sent
