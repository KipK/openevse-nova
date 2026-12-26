# Spec Delta

## ADDED Requirements

### Requirement: The MQTT section offers Home Assistant and commands
The MQTT section SHALL offer two checkboxes, "Home Assistant" and "Accept commands", with the stored values. Beside the second it SHALL say that anyone who can publish on the broker will be able to control the charge. Saving SHALL send each option only when the installer changed it on this page.

#### Scenario: Turned on
- **WHEN** the installer checks "Home Assistant" and saves
- **THEN** the option is stored with the other connection settings, without a restart

#### Scenario: Page left open
- **WHEN** "Accept commands" is turned off elsewhere, and a page opened before that saves another field
- **THEN** "Accept commands" stays off

#### Scenario: First visit
- **WHEN** the installer opens the MQTT section of a unit that never used them
- **THEN** both are unchecked

#### Scenario: French
- **WHEN** the page is in French
- **THEN** both labels and the text about the broker are in French

### Requirement: The MQTT section warns before Home Assistant is lost with MQTT
When the stored option "Home Assistant" is on and the installer unchecks MQTT, the MQTT section SHALL say, before saving, that the entities stay in Home Assistant as unavailable, and that unchecking "Home Assistant" first removes them.

#### Scenario: MQTT unchecked
- **WHEN** "Home Assistant" is stored on and the installer unchecks MQTT
- **THEN** the text is shown beside the save button

#### Scenario: Option never used
- **WHEN** "Home Assistant" is stored off and the installer unchecks MQTT
- **THEN** no such text is shown

### Requirement: The MQTT section tells when the broker refuses commands
While the status holds `commands_refused`, the MQTT section SHALL say beside the connection status that the broker does not let commands through and that the measurements still work. The text of the last error `refused` SHALL cover a refused topic as well as a refused connection.

#### Scenario: Commands refused
- **WHEN** the status is `connected` with `commands_refused` true
- **THEN** the section shows that text, and the connection reads as connected

#### Scenario: Commands accepted
- **WHEN** `commands_refused` is false
- **THEN** no such text is shown
