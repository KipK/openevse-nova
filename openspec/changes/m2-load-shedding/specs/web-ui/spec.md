# Spec Delta

## MODIFIED Requirements

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL offer the sections Wi-Fi, Status, Installer, MQTT, Load shedding and Developer, plus Home Assistant and Solar as placeholders, and the History tab as a placeholder. A placeholder SHALL show only that it is planned, with no control and no sample data.

#### Scenario: Open a planned section
- **WHEN** the user opens Solar
- **THEN** the page says it is planned for a later version and offers no control

#### Scenario: Open MQTT
- **WHEN** the installer opens MQTT
- **THEN** the page offers the MQTT settings and the connection status, not a placeholder

#### Scenario: Open Load shedding
- **WHEN** the installer opens Load shedding
- **THEN** the page offers the shedding settings and the shedding status, not a placeholder

### Requirement: The UI is served from the firmware image within its size budget
The UI SHALL consist of at most two assets served from the firmware image, whose gzip sizes as embedded total at most 102,400 B. It SHALL load no resource from any other origin (no CDN, font or image) and SHALL issue no request at load other than its two assets and the API calls of the data flow.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI assets totalling more than 102,400 B gzip
- **THEN** the UI check and the firmware build fail

#### Scenario: Design tokens add no asset
- **WHEN** the UI is built
- **THEN** exactly two files are written, `index.html` and `app.js`, and the design tokens apply

#### Scenario: Setup without internet
- **WHEN** a phone joined to the provisioning access point opens `http://192.168.4.1/`
- **THEN** the UI loads completely with no request to any other host

## ADDED Requirements

### Requirement: Load shedding is an option
Load shedding SHALL be an option that the installer turns on, off by default. While it is off, the Load shedding section SHALL show only the switch with its explanation, and SHALL keep the stored settings for the next time.

#### Scenario: Option off
- **WHEN** the installer opens the Load shedding section with load shedding off
- **THEN** only the switch and its explanation are shown, and turning it on shows the settings with their stored values

### Requirement: The installer configures load shedding
While load shedding is on, the Load shedding section SHALL offer the installer the shedding settings, each with a one-line explanation and an example, and SHALL ask for the PIN like the other installer pages without an installer session. It SHALL say which MQTT topics each limit needs and show when one is missing.

#### Scenario: Power limit without a power topic
- **WHEN** a power limit is set and no grid power topic is configured
- **THEN** the page says that the power limit needs the grid power topic in the MQTT section, with a link to it

#### Scenario: Current limit on one phase
- **WHEN** the installer phase count is 1
- **THEN** the text beside the current limit says that it is for a meter that gives amps but no power, and on three phases that it keeps each phase from being overloaded

#### Scenario: Refused by validation
- **WHEN** a PUT is answered 422 naming `refresh_delay_s`
- **THEN** the refresh delay field is marked with the reason and the other fields keep their input

### Requirement: The Load shedding section shows what shedding sees
The Load shedding section SHALL show the shedding state, the cap, each input it uses with its value and age, and, in fallback, the reason in plain words and what Nova does about it (pause or 6 A). It SHALL follow the state without a refresh control.

#### Scenario: Meter data too old
- **WHEN** `shedding.reason` is `input_stale` for grid power with fallback `stop`
- **THEN** the page says that the meter has not sent a recent value and that charging is paused until it does

#### Scenario: Waiting for readings
- **WHEN** `shedding.reason` is `waiting_readings`
- **THEN** the page says that Nova is waiting for a second meter reading before charging resumes

### Requirement: The MQTT section names the shedding topics plainly
The MQTT section SHALL offer the dynamic power limit topic and the voltage topic as optional, SHALL say that the power topic is required with a power limit and the current topics with a current limit, and on a single-phase unit SHALL label the L1 topic as the phase the charger is on. While shedding is enabled, saving MQTT settings SHALL warn that charging pauses until fresh meter readings arrive.

#### Scenario: Single-phase unit
- **WHEN** the installer phase count is 1 and the installer opens MQTT
- **THEN** the L1 topic is labelled as the current of the phase the charger is on, and an L2 or L3 topic and its reading are shown only while that topic is stored, so that it can be cleared

#### Scenario: Required and optional topics
- **WHEN** the installer opens MQTT
- **THEN** the text beside the power topic says that it is required with a power limit, the one beside each current topic that it is required with a current limit and stays empty otherwise, and the one beside the voltage topic that it is optional

#### Scenario: Save with shedding on
- **WHEN** shedding is enabled and the installer saves MQTT settings
- **THEN** the page warns before sending that charging pauses until fresh meter readings arrive

### Requirement: The Charge screen names load shedding
When load shedding binds or pauses the charge, the banner SHALL name load shedding and, in fallback, the reason in plain words, instead of "below minimum current", and the details view SHALL list the load shedding cap.

#### Scenario: Limited by shedding
- **WHEN** `binding` is `load_shedding` at 11000 mA
- **THEN** the banner says the current is reduced to protect the house supply, and the details list load shedding 11 A

#### Scenario: Paused for lack of room
- **WHEN** `binding` is `load_shedding` at 4000 mA and `shedding.state` is `active`
- **THEN** the banner says charging is paused because the house uses too much, and that it resumes by itself

#### Scenario: Paused in the 6 A fallback
- **WHEN** `shedding.fallback` is `min` and `binding` is `load_shedding` below 6000 mA
- **THEN** the banner says that the last meter values left no room for the car and that charging waits for new ones

#### Scenario: Paused by the fallback
- **WHEN** `binding` is `load_shedding` at 0 mA and `shedding.reason` is `input_stale`
- **THEN** the banner says charging is paused because the meter has not sent a recent value

### Requirement: Shedding texts are written for non-technical users
Every shedding text of the UI SHALL use everyday words, at most two short sentences per help line, and no protocol term (no "retained", "payload", "topic rev", "N1"), in English and French.

#### Scenario: Readability review
- **WHEN** the shedding texts are reviewed by a reader without technical background
- **THEN** each text is understood without explanation, or it is rewritten before the change is archived
