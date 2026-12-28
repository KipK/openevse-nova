## ADDED Requirements

### Requirement: Screen text setting
The page Light and screen SHALL offer who writes on the charger's two-line screen: the charger itself, Nova in English or Nova in French, whatever the language of the page. It SHALL say, whatever the charger, that this takes a two-line screen and a controller of version 8.2 or later. A save SHALL NOT ask for a restart, and SHALL NOT store what was typed for the light.

#### Scenario: Nothing chosen yet
- **WHEN** the installer opens the page on a unit where nothing was chosen
- **THEN** the charger's own text is selected

#### Scenario: Turned on
- **WHEN** the installer chooses French and saves
- **THEN** the document sent is {"display_text": "fr"} and the page does not ask for a restart

## MODIFIED Requirements

### Requirement: Light settings
The page Light and screen, « Voyant et écran » in French, SHALL offer the brightness and the brightness at rest in %, and the time without a change before rest in whole minutes, each with a slider. It SHALL say that this time also applies to a screen written by Nova, that the light goes to rest after it and comes back on a change or a fault, and that only chargers with a colour light on their Wi-Fi board have one. A save SHALL NOT ask for a restart.

#### Scenario: Light off at rest
- **WHEN** the user sets the brightness at rest to 0 %
- **THEN** the page says that the light goes off after the delay and comes back on a change or a fault

#### Scenario: Delay in minutes
- **WHEN** the user sets the delay to 5 minutes and saves
- **THEN** the document sent has `rest_delay_s` 300, and a stored delay of 90 s is shown as 2 minutes, without a decimal, and sent back as 90 when it is not touched

#### Scenario: Protected by default
- **WHEN** a user without a session opens Light and screen on a unit where nothing was chosen
- **THEN** the page shows the login, and its entry in the list has the padlock

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL show Charger status, language and theme first, then Charge (Schedule, Solar, Load shedding, Vehicle), Connections (Network, MQTT, Measurements) and Charger (Electrical installation, Safety once it has a setting, Energy counter, Light and screen, Firmware, Access), then Developer, and Home Assistant as a placeholder. The History tab is a placeholder too. A placeholder SHALL show only that it is planned, with no control and no sample data.

#### Scenario: Open a planned section
- **WHEN** the user opens Home Assistant
- **THEN** the page says it is planned for a later version and offers no control

#### Scenario: Open MQTT
- **WHEN** the installer opens MQTT
- **THEN** the page offers the MQTT settings and the connection status, not a placeholder

#### Scenario: Open Measurements
- **WHEN** the installer opens Measurements
- **THEN** the page offers the measurement rows with their topics and values, not a placeholder

#### Scenario: Open Load shedding
- **WHEN** the installer opens Load shedding
- **THEN** the page offers the shedding settings and the shedding status, not a placeholder

#### Scenario: Open Solar
- **WHEN** the installer opens Solar
- **THEN** the page offers the solar option, not a placeholder

#### Scenario: Open Schedule
- **WHEN** the user opens Schedule without an installer session, with the default protection
- **THEN** the page offers the schedule option, not a placeholder and not a PIN

#### Scenario: No Installer entry
- **WHEN** the user opens Settings
- **THEN** no entry is named Installer, and every setting of the former page is on one page of its subject

#### Scenario: Open Vehicle
- **WHEN** the installer opens Vehicle
- **THEN** the page offers the four topics, not a placeholder

#### Scenario: Open Light
- **WHEN** the installer opens Light and screen
- **THEN** the page offers the brightness, the brightness at rest, the delay before rest and the text of the screen, not a placeholder

### Requirement: Each controller setting is on the page of its subject
The web UI SHALL show the controller's maximum current, its hardware maximum and the service level on Electrical installation, the safety checks and the fault counters on Safety, the calibration on Energy counter, and the display type on Light and screen. Safety SHALL be listed in Settings.

#### Scenario: Energy counter open
- **WHEN** Energy counter is open and a user without a session opens it
- **THEN** the calibration is shown and can be changed, and no password is asked

#### Scenario: Safety
- **WHEN** a user without a session opens Safety
- **THEN** the login is shown
