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

#### Scenario: Light and screen on an updated unit
- **WHEN** a unit whose nine other pages were open is updated to an image with the page Light and screen, and a client without a token reads or writes `installer/led` or `installer/display-text`
- **THEN** each response is 401 "unauthorized", and the nine pages stay open
