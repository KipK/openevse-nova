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

### Requirement: History tab lists recent sessions
The History tab SHALL show the latest page on entry and refresh on reconnect or changed revision without polling. It SHALL offer older and newer pages, browser-local plug-in date and time or unknown date, charging duration and energy in kWh in English and French. Pending, incomplete, failed and empty states SHALL be distinguishable.

#### Scenario: Narrow phone [L1]
- **WHEN** a French reader opens History at 320 CSS px with an undated 1250 Wh charge lasting 90000 s
- **THEN** Date inconnue, 25:00:00 and 1,25 kWh are readable without horizontal scrolling

#### Scenario: Empty or failed [L1]
- **WHEN** the first page returns zero rows successfully without warnings
- **THEN** the tab says No charges yet or Aucune charge without a sample row or a paging control

#### Scenario: Changed while browsing [L1]
- **WHEN** the revision changes while an older page is in flight
- **THEN** the tab reloads the newest page and ignores the obsolete response

#### Scenario: Charge on a different day in UTC [L1]
- **WHEN** the recorded date is 23:30 UTC on 3 May and the browser zone is UTC+02:00
- **THEN** the local date shown is 4 May at 01:30, and the 900 s charge duration reads 15:00

#### Scenario: Degraded or unavailable [L1]
- **WHEN** history has pending rows or known gaps, or the request fails
- **THEN** the tab shows the corresponding notice in the chosen language, keeps available rows for a degraded response and never presents a failure as an empty history

#### Scenario: Dormant tab [L1]
- **WHEN** the user switches to Charge and another session ends
- **THEN** no history request runs until the user returns to History
