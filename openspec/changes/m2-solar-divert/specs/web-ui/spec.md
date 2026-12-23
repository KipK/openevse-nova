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

### Requirement: Battery power is shown with its direction
The Measurements page SHALL have the rows "Battery power" and "Solar power for the car", with the topics and readings of the installer measurements resource. The battery power row SHALL say in words whether the battery supplies power or charges, with the power as a positive number in W.

#### Scenario: Battery that charges
- **WHEN** the battery power reading is -800000 mW
- **THEN** the row says that the battery is charging with 800 W, with no minus sign

### Requirement: Saving MQTT or measurement settings warns in mode Solar
In mode Solar, the MQTT section and the Measurements section SHALL each warn, before saving, that the solar charge drops to 6 A, then pauses after the hold time if no new meter value arrives. The warning of load shedding SHALL stay beside it while load shedding is on.

#### Scenario: Save in mode Solar
- **WHEN** the mode is Solar, load shedding is off and the installer opens the MQTT or the Measurements section
- **THEN** the solar warning is shown beside the save button, and the one of load shedding is not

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
Every solar text of the UI SHALL use everyday words and no protocol term, in English and French, and SHALL say "firmware" in French.

#### Scenario: Review
- **WHEN** the solar texts are reviewed by a reader without technical background
- **THEN** each is understood without a glossary

## MODIFIED Requirements

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones and browsers request on their own. The gzip sizes of all these files, as embedded, SHALL total at most 110,592 B. The UI SHALL load no resource from any other origin, except a help text that the user opens. At load it SHALL request only its two assets and the API calls of the data flow, and over `https://` the manifest and its icon.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 110,592 B gzip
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

### Requirement: Useful measurement rows come first
Grid power, the voltage, every measurement that a limit of load shedding or the stored solar settings use and every measurement whose topic is stored SHALL be shown unfolded. The others SHALL be folded under one line that names them. On a single-phase unit the L1 row SHALL be named as the phase the charger is on, and L2 or L3 SHALL appear only while its topic is stored, so that it can be cleared.

#### Scenario: Load shedding off
- **WHEN** load shedding is off, and only the grid power topic is stored
- **THEN** grid power and the voltage are shown, and the currents and the received power limit are folded

#### Scenario: Current limit on three phases
- **WHEN** load shedding is on with a current limit on a three-phase unit and no current topic is stored
- **THEN** the L1, L2 and L3 rows are unfolded and marked as used by load shedding, even though no measurement at all is set up

#### Scenario: Stored topic of an unused measurement
- **WHEN** a power limit topic is stored and load shedding is off
- **THEN** its row is unfolded with its topic

#### Scenario: Single-phase unit
- **WHEN** the installer phase count is 1 and no L2 or L3 topic is stored
- **THEN** the L1 row is named as the current of the phase the charger is on, and no L2 or L3 row exists

#### Scenario: Car first
- **WHEN** the solar option is on with the grid surplus and car first
- **THEN** grid power and battery power are unfolded, and solar power for the car is folded

#### Scenario: Battery first without battery power
- **WHEN** the solar option is on with battery first and no battery power topic is stored
- **THEN** the battery power row is unfolded and not marked as used, because battery first works without it

#### Scenario: Solar option off
- **WHEN** the solar option is off and no topic of battery power or solar power for the car is stored
- **THEN** both rows are folded with the others

### Requirement: Each measurement row says what it is for
A row SHALL always say its unit, and the voltage and the received power limit that they are optional. It SHALL be marked as used by load shedding while a stored limit needs it, and as used by solar charging while the stored solar settings need it. Its help SHALL say when it is needed and when to leave it empty.

#### Scenario: Grid power needed
- **WHEN** load shedding is on with a power limit
- **THEN** the grid power row is marked as used by load shedding

#### Scenario: Required and optional topics
- **WHEN** the installer opens Measurements with load shedding off
- **THEN** the voltage row says that it is optional, no row is marked as used by load shedding, and the help of grid power and of the currents says which limit needs them

#### Scenario: Power limit row
- **WHEN** the installer unfolds the other measurements
- **THEN** the row is named "Power limit received" and says that the value comes from a topic, so that nobody types a limit in it

#### Scenario: Voltage not set
- **WHEN** no voltage topic is stored
- **THEN** the voltage row says that it is optional, and its help says that Nova then uses the voltage set by the installer

#### Scenario: Used by both
- **WHEN** load shedding is on with a power limit, and the solar option is on with the grid surplus
- **THEN** the grid power row is marked as used by both

### Requirement: Links between the settings pages never drop unsaved edits
While a form of the MQTT, Measurements, Load shedding or Solar section holds an unsaved edit, the section SHALL show, in place of each link to MQTT or Measurements, that the installer must save first. In Load shedding it SHALL add that charging pauses or drops to 6 A until the values arrive.

#### Scenario: Limit typed but not saved
- **WHEN** the installer types a current limit, no current topic is stored, and nothing is saved yet
- **THEN** the page says to save first and then set the current in Measurements, with no link

#### Scenario: Limit saved
- **WHEN** that current limit is then saved
- **THEN** the link to Measurements is shown, and the current rows it opens are unfolded and marked as used by load shedding

#### Scenario: Topic typed while MQTT is off
- **WHEN** MQTT is off and the installer has typed a topic without saving
- **THEN** the page says to save first and then turn MQTT on, with no link

#### Scenario: Solar setting typed but not saved
- **WHEN** the installer chooses car first, no battery power topic is stored, and nothing is saved yet
- **THEN** the Solar section says to save first and then open Measurements, with no link

### Requirement: Help opens in a small window on request
The Measurements, MQTT, Load shedding and Solar sections, and the extra host names of the Installer section, SHALL offer a "?" button beside the settings that have a help text. Its accessible name SHALL name that setting. It SHALL open a window over the page with the help text; closing it SHALL return the focus to the button and leave the page and its unsaved edits as they were. The setup steps SHALL offer no "?" button. While a window of the UI is open, the page behind it SHALL NOT scroll.

#### Scenario: Help of a setting
- **WHEN** the user presses "?" beside Grid power with the UI in French
- **THEN** a window named after that setting shows the French text of that topic

#### Scenario: Keyboard only
- **WHEN** the user opens a help window with Enter, moves with Tab and closes it with Escape
- **THEN** the focus goes to the close button, stays inside the window, and returns to the same "?" button

#### Scenario: Unsaved edit kept
- **WHEN** the installer has typed a topic without saving, opens a help window, follows its guide link and comes back
- **THEN** the typed topic is still in its field

#### Scenario: Small phone
- **WHEN** a help window is open at 360x640 in French, in the light or the dark theme
- **THEN** nothing scrolls sideways, the close button is visible, every target is at least 44 px, and the accessibility check finds no fault

#### Scenario: Screen reader
- **WHEN** the help text arrives after the window has opened
- **THEN** it is announced, and it is marked as English when the English text replaces a missing translation

#### Scenario: Page behind the window
- **WHEN** a short help text is open on a phone and the user scrolls, over the window or over the dimmed page
- **THEN** the page behind does not move, and it scrolls again once the window is closed

#### Scenario: Help for a proxy
- **WHEN** the installer presses "?" beside Extra host names
- **THEN** the window says what to type there for an https address, and links to the guide on https access

#### Scenario: Help of a solar setting
- **WHEN** the user presses "?" beside Home battery with the UI in French
- **THEN** a window shows the French text of that topic, which says that battery first needs a grid value in W and not in VA

### Requirement: Each field keeps one short line
Each field of the Measurements, MQTT, Load shedding and Solar sections SHALL have at most one explanation line, of at most 90 characters, in English and in French. The line SHALL say what to know to type the right value without Internet; the rest SHALL be in the help. Live values, states, warnings before a save, refusals, notices and lost settings SHALL stay whole.

#### Scenario: Measurements without help
- **WHEN** the installer opens Measurements without Internet
- **THEN** grid power says W or VA and not kW, car included, positive when taken from the grid; each current says A, car included; the voltage says V, optional, what the charger receives, for example 230 or 240 and not 120 or 400

#### Scenario: Received limit without help
- **WHEN** the installer unfolds "Power limit received" without Internet
- **THEN** its line says that it is optional, that it takes a topic and not a number, and that the value is in W or VA and sent as a retained message, and "Use retained values" says to leave it off even with a received limit

#### Scenario: Load shedding without help
- **WHEN** the installer turns load shedding on without Internet
- **THEN** each limit has its example and says what it counts, the delay before a value is too old gives its example, the wait says to keep 60 because a shorter one can push the house over the limit, and the choice for a stopped meter says to pause if in doubt

#### Scenario: Save without help
- **WHEN** load shedding is on and the installer opens MQTT or Measurements without Internet
- **THEN** the whole warning is shown before the save

#### Scenario: Solar settings without help
- **WHEN** the installer turns the solar option on without Internet
- **THEN** every line and notice of "The installer configures solar charging" is shown, and each "?" says that the help is on the Internet
