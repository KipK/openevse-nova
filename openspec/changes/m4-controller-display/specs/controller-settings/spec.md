## MODIFIED Requirements

### Requirement: Access to the resources of the controller
`installer/controller` SHALL always need an installer session. `installer/controller/calibration` SHALL belong to the Energy counter page and `installer/controller/display` to the page Light and screen: they need a session unless that page is open.

#### Scenario: Energy counter open
- **WHEN** only Energy counter is open and a client without a token reads the three resources
- **THEN** the calibration answers 200, and the two others 401

#### Scenario: Light and screen open
- **WHEN** only Light and screen is open and a client without a token changes the display type
- **THEN** it is written, and the same client with only Firmware open gets 401
