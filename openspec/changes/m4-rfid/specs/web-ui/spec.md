## REMOVED Requirements

### Requirement: Settings are split into sections with planned placeholders
**Reason**: the last placeholder, Home Assistant, is no longer needed: its option is on the MQTT page.
**Migration**: replaced by "Settings are split into sections".

## MODIFIED Requirements

### Requirement: The main action matches the situation
The main button SHALL offer "Switch back to Normal" in Off, "Pause" while Nova requests charging with a vehicle connected, "Start without badge" while one awaits a badge with remote start on, "Resume" when paused by the user or externally, "Resume without limit" when the session limit is reached without such a pause, whatever else is awaited, a countdown with "Stay paused" during an automatic resume, "Stay paused" while waiting for sun or a slot, else nothing, never a clickable placeholder.

#### Scenario: Automatic resume pending
- **WHEN** `paused_by` is `min_off_time` with `resume_in_ms: 42000`
- **THEN** the screen shows "Resumes in 0:42" and the action "Stay paused"

#### Scenario: Paused by the user without sun
- **WHEN** the mode is Solar, the user paused the charge and only the solar cap is under 6000 mA
- **THEN** "Resume" is offered, as with enough sun

#### Scenario: Waiting for sun
- **WHEN** the mode is Solar, a vehicle is connected and the charge is paused by Nova because the surplus is too small
- **THEN** "Stay paused" is offered without a countdown, and Boost is offered beside it to charge now

#### Scenario: Resume undone
- **WHEN** the user presses Resume without sun, then "Stay paused"
- **THEN** the screen says that the user paused the charge, and offers "Resume"

#### Scenario: Session limit reached
- **WHEN** the closed gates are only `session_limit` and a vehicle is connected
- **THEN** "Resume without limit" is offered and sends the resume command

#### Scenario: Session limit reached at night in mode Solar
- **WHEN** the session limit is reached in mode Solar and there is no sun either
- **THEN** "Resume without limit" is offered, not "Stay paused"

#### Scenario: Waiting for a slot
- **WHEN** the mode is Scheduled, a vehicle is connected and the closed gates are only `schedule`
- **THEN** "Stay paused" is offered without a countdown, with Boost beside it

#### Scenario: Badge required
- **WHEN** a connected car waits for a badge in mode Normal
- **THEN** "Start without badge" is offered with remote start on, and no start is offered with it off

## ADDED Requirements

### Requirement: Settings are split into sections
Settings SHALL show Charger status, language and theme first, then Charge (Schedule, Solar, Load shedding, Vehicle), Connections (Network, MQTT, Measurements) and Charger (Electrical installation, Safety once it has a setting, Energy counter, Light and screen, Firmware, Access), then Developer. Every entry SHALL open a page that works: no placeholder.

#### Scenario: No Home Assistant entry
- **WHEN** the user opens Settings
- **THEN** no entry is named Home Assistant, and its option stays on the MQTT page

#### Scenario: Open MQTT
- **WHEN** the installer opens MQTT
- **THEN** the page offers the MQTT settings and the connection status

#### Scenario: Open Measurements
- **WHEN** the installer opens Measurements
- **THEN** the page offers the measurement rows with their topics and values

#### Scenario: Open Load shedding
- **WHEN** the installer opens Load shedding
- **THEN** the page offers the shedding settings and the shedding status

#### Scenario: Open Solar
- **WHEN** the installer opens Solar
- **THEN** the page offers the solar option

#### Scenario: Open Schedule
- **WHEN** the user opens Schedule without an installer session, with the default protection
- **THEN** the page offers the schedule option and no PIN

#### Scenario: No Installer entry
- **WHEN** the user opens Settings
- **THEN** no entry is named Installer, and every setting of the former page is on one page of its subject

#### Scenario: Open Vehicle
- **WHEN** the installer opens Vehicle
- **THEN** the page offers the four topics

#### Scenario: Open Light
- **WHEN** the installer opens Light and screen
- **THEN** the page offers the brightness, the brightness at rest, the delay before rest and the text of the screen

### Requirement: Badge settings on Access
Access SHALL show reader status, the two switches and the badge names with Add and Remove in English and French. Add SHALL ask for a name, then for the badge, show the remaining time and allow cancelling. Enabling remote start SHALL require confirmation that anyone on the local network can start without a badge, and that accepted MQTT commands can do so too.

#### Scenario: Where a start without a badge is possible
- **WHEN** the installer reads the switch of the remote start
- **THEN** its label says that it concerns the web page and MQTT, and a "?" beside it opens a short help on the badges

#### Scenario: Confirm the scope
- **WHEN** the installer turns on remote start and dismisses the warning
- **THEN** the page sends no change

#### Scenario: Already enrolled
- **WHEN** the reader reports a known badge during Add
- **THEN** the page explains that it already exists and adds nothing

#### Scenario: Broken reader
- **WHEN** the reader fails
- **THEN** Access shows the error and still offers to turn protection off

### Requirement: Charge explains access
Charge SHALL explain a badge wait, unknown badge or access error in both languages. While waiting with remote start enabled, a connected vehicle and a mode other than Off, it SHALL offer an explicit Resume without a badge, using the existing Resume action where available. It SHALL preserve the warning when Resume ends a reached limit and SHALL never submit automatically.

#### Scenario: Plain wait
- **WHEN** the car needs permission and remote start is off
- **THEN** Charge asks for a badge and offers no badge-free start

#### Scenario: Wait during a slot
- **WHEN** the car awaits permission in an active slot and remote start is enabled
- **THEN** the user can start it without changing mode or requesting Boost

#### Scenario: Reached limit
- **WHEN** Resume would both grant access and remove a reached limit
- **THEN** the action makes both consequences clear before the user presses it
