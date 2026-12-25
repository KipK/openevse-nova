# Spec Delta

## ADDED Requirements

### Requirement: The MQTT section offers Home Assistant and commands
The MQTT section SHALL offer two checkboxes, "Home Assistant" and "Accept commands", with the stored values. Beside the second it SHALL say that anyone who can publish on the broker will be able to control the charge. Saving SHALL send both.

#### Scenario: Turned on
- **WHEN** the installer checks "Home Assistant" and saves
- **THEN** the option is stored with the other connection settings, without a restart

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
