## MODIFIED Requirements

### Requirement: The installer chooses which pages ask for the password
Nova SHALL keep a set of open pages among Schedule, Solar, Load shedding, Vehicle, Network, MQTT, Measurements, Energy counter, Light and screen, and Firmware. By default only Schedule SHALL be open. The routes of an open page SHALL need no session: where another requirement asks for an installer session on such a route, the open page stands for it.

#### Scenario: Load shedding opened
- **WHEN** Load shedding is open and a client without a token puts valid shedding settings
- **THEN** they are stored, and `installer/mqtt` still answers 401 to that client

#### Scenario: Updated unit
- **WHEN** a unit with a password is updated from an image without this choice
- **THEN** Schedule is open and every other page needs a session

#### Scenario: Page closed again
- **WHEN** Solar is taken out of the open pages and a client without a token puts solar settings
- **THEN** the response is 401 "unauthorized" and nothing changes

#### Scenario: Old token on an open page
- **WHEN** a client sends an expired token to a route of an open page
- **THEN** the request is processed as without a token

#### Scenario: Light on an updated unit
- **WHEN** a unit whose nine other pages were open is updated to an image with the page Light and screen, and a client without a token reads or writes `installer/led` or `installer/display-text`
- **THEN** each response is 401 "unauthorized", and the nine pages stay open

### Requirement: Installer commands come only from an installer request
An installer command SHALL come only from a request with a live installer session, or from a request on an open page for a command of that page: the restart for Firmware, the display type for Light and screen, the calibration for Energy counter, no other. None SHALL be reachable from MQTT, the routes open to all, the debug console or an automatic decision. The debug console keeps its own controller restart, by its own rules.

#### Scenario: From MQTT
- **WHEN** any message is received on any MQTT topic
- **THEN** no installer command is sent

#### Scenario: Session ended before the request
- **WHEN** the installer session has expired, and the page of the command is not open
- **THEN** the response is 401 and nothing is sent

#### Scenario: Calibration on an open page
- **WHEN** Energy counter is open and a client without a token sets the calibration, then turns a safety check off
- **THEN** the calibration is written, and the second response is 401 and sends nothing
