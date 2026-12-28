## ADDED Requirements

### Requirement: Light settings
The page Light, « Voyant » in French, SHALL offer the brightness and the brightness at rest in %, and the time without a change before rest in whole minutes, each with a slider. It SHALL say that the light goes to rest after this time and comes back on a change or a fault, and that only chargers with a colour light on their Wi-Fi board have one. A save SHALL NOT ask for a restart.

#### Scenario: Light off at rest
- **WHEN** the user sets the brightness at rest to 0 %
- **THEN** the page says that the light goes off after the delay and comes back on a change or a fault

#### Scenario: Delay in minutes
- **WHEN** the user sets the delay to 5 minutes and saves
- **THEN** the document sent has `rest_delay_s` 300, and a stored delay of 90 s is shown as 2 minutes, without a decimal, and sent back as 90 when it is not touched

#### Scenario: Protected by default
- **WHEN** a user without a session opens Light on a unit where nothing was chosen
- **THEN** the page shows the login, and its entry in the list has the padlock

## MODIFIED Requirements

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL show Charger status, language and theme first, then Charge (Schedule, Solar, Load shedding, Vehicle), Connections (Network, MQTT, Measurements) and Charger (Electrical installation, Safety once it has a setting, Energy counter, Light, Firmware, Access), then Developer, and Home Assistant as a placeholder. The History tab is a placeholder too. A placeholder SHALL show only that it is planned, with no control and no sample data.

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
- **WHEN** the installer opens Light
- **THEN** the page offers the brightness, the brightness at rest and the delay before rest, not a placeholder

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones and browsers request on their own. The gzip sizes of all these files, as embedded, SHALL total at most 131,072 B. The UI SHALL load no resource from any other origin, except a help text that the user opens. At load it SHALL request only its two assets and the API calls of the data flow, and over `https://` the manifest and its icon.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 131,072 B gzip
- **THEN** the UI check and the firmware build fail

#### Scenario: Design tokens add no asset
- **WHEN** the page is loaded over `http://`
- **THEN** it requests exactly two files, `index.html` and `app.js`, and the design tokens apply

#### Scenario: Unexpected file in the build
- **WHEN** the UI build writes a file other than `index.html`, `app.js`, `success.html`, `apple-touch-icon.png`, `icon-512.png` and `manifest.webmanifest`
- **THEN** the UI check fails

#### Scenario: Setup without internet
- **WHEN** a phone joined to the provisioning access point opens `http://192.168.4.1/`
- **THEN** the UI loads completely with no request to any other host
