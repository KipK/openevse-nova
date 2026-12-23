# Spec Delta

## ADDED Requirements

### Requirement: Solar charging is an option
Solar charging SHALL be an option that the installer turns on, off by default. While it is off, the Solar section SHALL show only the switch with its explanation and keep the stored settings, and the Charging screen SHALL NOT offer mode Solar unless it is the mode in force.

#### Scenario: Option off
- **WHEN** the installer opens the Solar section with the option off
- **THEN** only the switch and its explanation are shown

#### Scenario: Mode offered
- **WHEN** a state arrives with `solar.enabled` true
- **THEN** the Charging screen offers Normal, Solar and Off without a reload

#### Scenario: Turned off in mode Solar
- **WHEN** the installer saves the option off and the answer is 409 `solar_mode_active`
- **THEN** the page says to choose Normal or Off on the Charging screen first

### Requirement: The installer configures solar charging
While the option is on, the Solar section SHALL offer the reference, accepted grid power, hold time, home battery and the refresh delay, each with one short line and a "?" help. It SHALL say that load shedding shares the refresh delay and reacts later to a dead meter when it is longer, SHALL hide the battery with the reference solar power for the car and accepted grid power with battery first, and SHALL say which measurement is missing, with a link to where it is set.

#### Scenario: Battery first
- **WHEN** the installer chooses battery first
- **THEN** accepted grid power is not shown, and the page says that Nova leaves about 200 W to the grid so that the battery keeps priority

#### Scenario: Battery power missing
- **WHEN** car first is chosen and the battery power is not configured
- **THEN** a notice says that the battery power is needed and links to where it is set

#### Scenario: Solar power for the car
- **WHEN** the installer chooses this reference
- **THEN** its line says that Nova uses the value as it is, without subtracting the house, and the battery choice is not shown

#### Scenario: Accepted grid power enough to charge alone
- **WHEN** the accepted grid power is at least 6 A of the configured phases
- **THEN** the page says that the car can then charge at 6 A without any sun, at night too

#### Scenario: What accepted grid power does
- **WHEN** the installer reads the line of accepted grid power
- **THEN** it says that Nova buys it only to reach the 6 A that a car needs, and that above it the car takes the sun alone

#### Scenario: Three-phase charger
- **WHEN** the installer phase count is 3
- **THEN** the page says that charging starts at about 4,100 W of sun, also for a car that uses one phase

#### Scenario: Panels that never export
- **WHEN** the reference is the grid surplus
- **THEN** its line says that charging starts only if the meter shows power going to the grid, and its help says that with panels limited to zero export a home automation must work out the spare power, with a link to the guide

#### Scenario: Solar settings without help
- **WHEN** the installer opens the Solar section without Internet, with the option on
- **THEN** every line and notice of this requirement is shown, and every "?" says that the help is on the Internet

### Requirement: The Solar section shows the meter in words
While the option is on, the Solar section SHALL show the live value of each input it uses as a sentence, naming the direction of the grid and battery power, and how to check them, so that a reversed sign is seen.

#### Scenario: Exporting
- **WHEN** `solar.grid_power_w` is -1200
- **THEN** the page says "Right now: 1,200 W go to the grid", and tells to compare it with the meter

#### Scenario: Battery charging
- **WHEN** `solar.battery_power_w` is -800
- **THEN** the page says that the battery is charging with 800 W

#### Scenario: No value
- **WHEN** `solar.grid_power_w` is null
- **THEN** the page says that no recent value arrives and links to where the measurement is set

### Requirement: The Measurements page offers the solar rows when needed
The Measurements page SHALL have the rows "Battery power" and "Solar power for the car", shown like the other rows that an enabled option needs: battery power with the grid surplus and a home battery, marked optional with battery first; solar power for the car with that reference.

#### Scenario: Car first
- **WHEN** the option is on with the grid surplus and car first
- **THEN** the rows grid power and battery power are among the needed ones, and solar power for the car is not

#### Scenario: Solar option off
- **WHEN** the solar option is off
- **THEN** both rows are with the ones not needed

### Requirement: Texts too long together are explained
When a save of the MQTT or the Measurements section is answered 422 `texts_too_long`, the page SHALL say that the texts of both pages are too long together and how many characters to remove, with every input kept and no single field marked as wrong.

#### Scenario: Topics too long
- **WHEN** a save of Measurements is answered `texts_too_long` with `over_bytes` 12
- **THEN** the page says to shorten the topics, or the texts of the MQTT page, by 12 characters, and every row keeps its input

### Requirement: The Charging screen says what the sun allows
In mode Solar the banner SHALL say in plain words what decides the current when solar binds: following the surplus, holding 6 A with the time left, waiting for enough sun, or no recent meter value with its reason. When another cap or pause decides, the banner SHALL name that one. The details SHALL list the solar cap.

#### Scenario: Hold
- **WHEN** `solar.state` is `holding` with `hold_left_ms` 240000 and solar binds
- **THEN** the banner says that there is not enough sun, that charging goes on at 6 A, and that it pauses in 4:00 unless the sun comes back

#### Scenario: Waiting
- **WHEN** `solar.state` is `waiting` and `binding` is `solar`
- **THEN** the banner says that the car is not charging, that Nova starts by itself when there is enough sun, and that Normal charges now; it does not say "below minimum current"

#### Scenario: Paused by the user in mode Solar
- **WHEN** the mode is Solar and the status is a user pause
- **THEN** the banner says that the user paused the charge, and offers Resume

#### Scenario: Resume without sun
- **WHEN** the user presses Resume in mode Solar and only the sun is missing
- **THEN** no error is shown, and the banner says that charging starts by itself when there is enough sun

#### Scenario: No recent value
- **WHEN** `solar.state` is `no_data` with reason `input_stale`
- **THEN** the banner says that no recent value has arrived and, while `hold_left_ms` is present, that charging goes on at 6 A and pauses in that time, else that charging is paused

#### Scenario: Smallest phone
- **WHEN** each of these banners is shown at 360×640 in French with three modes
- **THEN** the screen does not scroll

### Requirement: Solar texts are written for non-technical users
Every solar text of the UI SHALL use everyday words and no protocol term, in English and French, and SHALL say "firmware" in French. A field SHALL have at most one explanation line, of at most 90 characters; the rest SHALL be in its help text. Fields that take a power SHALL say "W or VA" ("W ou VA").

#### Scenario: Review
- **WHEN** the solar texts are reviewed by a reader without technical background
- **THEN** each is understood without a glossary

#### Scenario: Help of a solar setting
- **WHEN** the user presses "?" beside Home battery with the UI in French
- **THEN** a window shows the French text of that topic, which says that battery first needs a grid value in W and not in VA

## MODIFIED Requirements

### Requirement: The UI is served from the firmware image within its size budget
The UI SHALL consist of at most two assets served from the firmware image, whose gzip sizes as embedded total at most 110,592 B. It SHALL load no resource from any other origin (no CDN, font or image), with one exception: a help text that the user opens. It SHALL issue no request at load other than its two assets and the API calls of the data flow.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI assets totalling more than 110,592 B gzip
- **THEN** the UI check and the firmware build fail

#### Scenario: Design tokens add no asset
- **WHEN** the UI is built
- **THEN** exactly two files are written, `index.html` and `app.js`, and the design tokens apply

#### Scenario: Setup without internet
- **WHEN** a phone joined to the provisioning access point opens `http://192.168.4.1/`
- **THEN** the UI loads completely with no request to any other host

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL offer the sections Wi-Fi, Status, Installer, MQTT, Measurements, Load shedding, Solar and Developer, plus Home Assistant as a placeholder, and the History tab as a placeholder. A placeholder SHALL show only that it is planned, with no control and no sample data.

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

### Requirement: The main action matches the situation
The main button SHALL offer "Switch back to Normal" in mode Off, "Pause" while Nova requests charging with a vehicle connected, "Resume" when paused by the user or externally, a countdown with "Stay paused" during an automatic resume, "Stay paused" while the charge waits for the sun, and SHALL be hidden when no action applies. It SHALL never be a clickable placeholder.

#### Scenario: Automatic resume pending
- **WHEN** `paused_by` is `min_off_time` with `resume_in_ms: 42000`
- **THEN** the screen shows "Resumes in 0:42" and the action "Stay paused"

#### Scenario: Paused by the user without sun
- **WHEN** the mode is Solar, the user paused the charge and only the solar cap is under 6000 mA
- **THEN** "Resume" is offered, as with enough sun

#### Scenario: Waiting for sun
- **WHEN** the mode is Solar, a vehicle is connected and the charge is paused by Nova because the surplus is too small
- **THEN** "Stay paused" is offered without a countdown, and the mode selector stays available to charge now in mode Normal

#### Scenario: Resume undone
- **WHEN** the user presses Resume without sun, then "Stay paused"
- **THEN** the screen says that the user paused the charge, and offers "Resume"
