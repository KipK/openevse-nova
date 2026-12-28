## MODIFIED Requirements

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL show Charger status, language and theme first, then Charge (Schedule, Solar, Load shedding, Vehicle), Connections (Network, MQTT, Measurements) and Charger (Electrical installation, Safety once it has a setting, Energy counter, Light and screen, Firmware, Access), then Developer, and Home Assistant as a placeholder. A placeholder SHALL show only that it is planned, with no control and no sample data.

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

## ADDED Requirements

### Requirement: The History tab lists the last sessions
The History tab SHALL show the listed sessions, newest first, each with its plug-in date and time in the time zone of the browser, its energy in kWh and its charging time. It SHALL read them when it opens, after a reconnection and when a session ends while it is shown, and never on a timer. It SHALL say that sessions under 0.1 kWh are left out and that the time leaves out the pauses.

#### Scenario: Narrow phone in French
- **WHEN** the tab shows at 320 px wide a session without a date of 12400 Wh and 90000 s
- **THEN** « Date inconnue », « 12,4 kWh » and « 25:00:00 » are shown without horizontal scrolling

#### Scenario: Date in the zone of the browser
- **WHEN** a session started on 3 May at 23:30 UTC and the browser is at UTC+2
- **THEN** its date is 4 May at 01:30

#### Scenario: No session yet
- **WHEN** the history is empty
- **THEN** the tab says that there is no charge yet

#### Scenario: Failed read
- **WHEN** the history cannot be read
- **THEN** the tab says so, and never says that there is no charge

#### Scenario: Session that ends while the tab is shown
- **WHEN** the vehicle is unplugged after 5000 Wh while the tab is open
- **THEN** the session appears at the top without an action of the user

#### Scenario: Next vehicle at once
- **WHEN** the page never saw the session closed, and `session_wh` goes from 5000 to 0
- **THEN** the list is read again
