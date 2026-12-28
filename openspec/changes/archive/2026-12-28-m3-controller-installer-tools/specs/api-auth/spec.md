## ADDED Requirements

### Requirement: Installer commands come only from an installer request
An installer command SHALL come only from a request with a live installer session, or from a request on an open page for a command of that page: the restart and the display type for Firmware, the calibration for Energy counter, no other. None SHALL be reachable from MQTT, the routes open to all, the debug console or an automatic decision. The debug console keeps its own controller restart, by its own rules.

#### Scenario: From MQTT
- **WHEN** any message is received on any MQTT topic
- **THEN** no installer command is sent

#### Scenario: Session ended before the request
- **WHEN** the installer session has expired, and the page of the command is not open
- **THEN** the response is 401 and nothing is sent

#### Scenario: Calibration on an open page
- **WHEN** Energy counter is open and a client without a token sets the calibration, then turns a safety check off
- **THEN** the calibration is written, and the second response is 401 and sends nothing

## MODIFIED Requirements

### Requirement: Installer controller commands need an installer grant
Persistent controller current, hardware maximum, heartbeat-acknowledge, cable detection, service level, safety check, boot lock, current calibration, display type, fault counter and restart commands SHALL be representable only as installer commands. Encoding one SHALL consume an unexpired grant that only the auth module can create, for that command, from a live installer session or while a page of the command is open, valid for at most 10 s. No build option SHALL add them to normal commands.

#### Scenario: Expired grant
- **WHEN** an installer command is encoded with a grant whose expiry has passed
- **THEN** no frame is produced and an error is returned

#### Scenario: Normal commands
- **WHEN** the normal command type is inspected in any build configuration
- **THEN** it has no persistent current, hardware maximum or heartbeat-acknowledge variant, and cannot turn the cable detection, a safety check or the boot lock on or off

#### Scenario: Grant outside a session
- **WHEN** a grant is requested with an expired or unknown token, for a command whose page is not open
- **THEN** none is issued

#### Scenario: Grant for a command of another page
- **WHEN** all nine pages are open and a grant is requested without a session for the hardware maximum, the cable detection, a safety check or the fault counters
- **THEN** none is issued

#### Scenario: Grant for a command of an open page
- **WHEN** only Firmware is open and grants are requested without a session for the restart and for the calibration
- **THEN** the first is issued and the second is not

#### Scenario: Grant created elsewhere
- **WHEN** code in any workspace crate other than the auth module creates a grant
- **THEN** the build fails
