## MODIFIED Requirements

### Requirement: The installer chooses which pages ask for the password
Nova SHALL keep a set of open pages among Schedule, Solar, Load shedding, Vehicle, Network, MQTT, Measurements, Energy counter, Light and Firmware. By default only Schedule SHALL be open. The routes of an open page SHALL need no session: where another requirement asks for an installer session on such a route, the open page stands for it.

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
- **WHEN** a unit whose nine other pages were open is updated to an image with the page Light, and a client without a token reads or writes `installer/led`
- **THEN** each response is 401 "unauthorized", and the nine pages stay open

### Requirement: Three pages always ask for the password
Access, Electrical installation and Safety SHALL never be open. Their routes SHALL need a live session whatever is stored: the installer limits, the nominal voltage, `installer/controller`, the extra host names, the choice of the open pages, the password change, the factory reset and the debug console commands.

#### Scenario: Every other page open
- **WHEN** all ten pages that can be open are and a client without a token reads or writes `installer/limits`, `installer/voltage`, `installer/controller` or `installer/host-names`, or writes `installer/access`
- **THEN** each response is 401 "unauthorized" and nothing changes

#### Scenario: Stored choice with unknown pages
- **WHEN** the stored choice has every bit set, those of no known page included
- **THEN** the ten pages are open and the routes of the three others still answer 401
