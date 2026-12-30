# web-ui Delta Specification

## RENAMED Requirements

- FROM: `### Requirement: The Vehicle section sets the topics`
- TO: `### Requirement: The Vehicle section sets the sources`

## MODIFIED Requirements

### Requirement: The installer configures load shedding
While load shedding is on, the Load shedding section SHALL offer the installer the shedding settings, each with one short line, with an example where it helps to type the value, and SHALL ask for the PIN like the other installer pages without an installer session. It SHALL say which measurement a limit needs when it is missing.

#### Scenario: Power limit without a power topic
- **WHEN** a power limit is set and no grid power source is configured
- **THEN** the page says that the power limit needs the grid power, with a link to Measurements once the limit is saved

#### Scenario: Current limit on one phase
- **WHEN** the installer phase count is 1
- **THEN** the line of the current limit says that it is for a meter that gives only amps, and on three phases that it counts the car, each with the main breaker as its example

#### Scenario: Refused by validation
- **WHEN** a PUT is answered 422 naming `refresh_delay_s`
- **THEN** the refresh delay field is marked with the reason and the other fields keep their input

### Requirement: The installer configures measurements
The Measurements section SHALL offer one row per measurement, with its name, one short line on what to send, its source, any MQTT topic and its latest value, and the option "Use retained values" below the rows. One save SHALL store them all. It SHALL ask for the PIN like the other installer pages without an installer session, and SHALL offer disabled, MQTT or HTTP for each row.

#### Scenario: Topic saved
- **WHEN** MQTT is on and the installer types a grid power topic and saves
- **THEN** one PUT carries every topic and "use retained values" as shown, and the page says that Nova reconnects

#### Scenario: Topic saved with MQTT off
- **WHEN** MQTT is off and the installer saves a topic
- **THEN** the page says that the topic is saved, and does not say that Nova reconnects

#### Scenario: Retained option saved
- **WHEN** the installer ticks "Use retained values" and saves
- **THEN** the PUT carries `use_retained` true

#### Scenario: Retained option kept
- **WHEN** "use retained values" is stored on and the installer changes a topic and saves without touching the checkbox
- **THEN** the PUT carries `use_retained` true

#### Scenario: Topic refused
- **WHEN** a PUT is answered 422 naming the L1 topic
- **THEN** the L1 row is visible and marked with the reason, and the other rows keep their input

#### Scenario: Refresh while typing
- **WHEN** the page refreshes its values while the installer types a topic
- **THEN** the typed topic is kept and no row moves

### Requirement: Useful measurement rows come first
Grid power, the voltage, every measurement that a limit of load shedding or the stored solar settings use and every measurement whose source is stored SHALL be shown unfolded. The others SHALL be folded under one line that names them. On a single-phase unit the L1 row SHALL be named as the phase the charger is on, and L2 or L3 SHALL appear only while its source is stored, so that it can be cleared.

#### Scenario: Load shedding off
- **WHEN** load shedding is off, and only the grid power source is stored
- **THEN** grid power and the voltage are shown, and the currents and the received power limit are folded

#### Scenario: Current limit on three phases
- **WHEN** load shedding is on with a current limit on a three-phase unit and no current source is stored
- **THEN** the L1, L2 and L3 rows are unfolded and marked as used by load shedding, even though no measurement at all is set up

#### Scenario: Stored topic of an unused measurement
- **WHEN** a power limit topic is stored and load shedding is off
- **THEN** its row is unfolded with its topic

#### Scenario: Single-phase unit
- **WHEN** the installer phase count is 1 and no L2 or L3 source is stored
- **THEN** the L1 row is named as the current of the phase the charger is on, and no L2 or L3 row exists

#### Scenario: Car first
- **WHEN** the solar option is on with the grid surplus and car first
- **THEN** grid power and battery power are unfolded, and solar power for the car is folded

#### Scenario: Battery first without battery power
- **WHEN** the solar option is on with battery first and no battery power source is stored
- **THEN** the battery power row is unfolded and not marked as used, because battery first works without it

#### Scenario: Solar option off
- **WHEN** the solar option is off and no source of battery power or solar power for the car is stored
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
- **THEN** the row is named "Power limit received" and says that the value comes from an external source, so that nobody types a limit in it

#### Scenario: Voltage not set
- **WHEN** no voltage source is stored
- **THEN** the voltage row says that it is optional, and its help says that Nova then uses the voltage set by the installer

#### Scenario: Used by both
- **WHEN** load shedding is on with a power limit, and the solar option is on with the grid surplus
- **THEN** the grid power row is marked as used by both

### Requirement: The received power limit row says when it applies
The row "Power limit received" SHALL say that the value must be sent retained, unless its source is HTTP. Its help SHALL say that it can only lower the power limit of load shedding, that a save or a restart forgets it, and that the limit of the Load shedding section applies until a value arrives.

#### Scenario: Limit forgotten by a save
- **WHEN** a limit of 4000 W was received live, the configured limit is 9000 W, and the installer saves either section
- **THEN** the row says that nothing arrived yet, until the limit is received again, and its help says that the power limit of Load shedding applies meanwhile

#### Scenario: Retained limit with the option off
- **WHEN** "use retained values" is off and the broker holds a retained power limit
- **THEN** the row shows that limit after the save, marked as retained

#### Scenario: Limit over HTTP
- **WHEN** the installer chooses HTTP for the received power limit
- **THEN** the row does not speak of a retained message, and its help says that the power limit of Load shedding applies until a value arrives

### Requirement: Measurement rows show live values or what is wrong
Each row SHALL show its latest value, or why it is refused, with its age, or that it is not set up or that nothing arrived yet. It SHALL mark a retained value, and a value that load shedding reports as too old or refuses. For MQTT rows the page SHALL report broker outages and link to MQTT. It SHALL read the values when it opens and refresh them while it stays visible, at most every 5 s.

#### Scenario: Reading with an error
- **WHEN** the latest grid power reading is the error `not_a_number`
- **THEN** the grid power row says that the topic receives a value that is not a number, with its age

#### Scenario: Only retained messages
- **WHEN** MQTT is connected, "use retained values" is off, and the grid power topic is stored but has no reading
- **THEN** the row says that nothing arrived yet, and that the ignored messages are counted on the MQTT page

#### Scenario: Retained reading
- **WHEN** the grid power reading has `retained` true
- **THEN** the row shows the value with a marker saying it is a retained value whose measurement age is unknown

#### Scenario: Meter stopped
- **WHEN** the state reports the grid power input of load shedding as `stale`, and its latest value is 300000 ms old
- **THEN** the row shows the value, its age and that it is too old

#### Scenario: Impossible value
- **WHEN** a meter sends milliamperes, the latest current reads 12000 A, and the state reports this input of load shedding as `error`
- **THEN** the row shows the value, its age and that load shedding refuses it

#### Scenario: Broker not connected
- **WHEN** a row uses MQTT and `mqtt_state` is `backoff`
- **THEN** the page says that no new value arrives over MQTT because Nova is not connected to the broker, with a link to MQTT

### Requirement: Saving MQTT or measurement settings warns while load shedding is on
While load shedding is on, the MQTT section and the Measurements section SHALL each warn, before saving, that charging pauses or drops to 6 A until two new meter values arrive, which can take more than a minute, and that it stays so without any one of the inputs that load shedding needs.

#### Scenario: Save with shedding on
- **WHEN** load shedding is on and the installer opens the MQTT or the Measurements section
- **THEN** the warning is shown beside the save button

#### Scenario: Save that removes a needed topic
- **WHEN** load shedding is on with a power limit and the installer removes the grid power source, or turns off MQTT while it supplies grid power
- **THEN** the warning shown before the save says that charging stays paused or at 6 A without it

### Requirement: Links between the settings pages never drop unsaved edits
While a form of the MQTT, Measurements, Load shedding or Solar section holds an unsaved edit, the section SHALL show, in place of each link to MQTT or Measurements, that the installer must save first. In Load shedding it SHALL add that charging pauses or drops to 6 A until the values arrive.

#### Scenario: Limit typed but not saved
- **WHEN** the installer types a current limit, no current source is stored, and nothing is saved yet
- **THEN** the page says to save first and then set the current in Measurements, with no link

#### Scenario: Limit saved
- **WHEN** that current limit is then saved
- **THEN** the link to Measurements is shown, and the current rows it opens are unfolded and marked as used by load shedding

#### Scenario: Topic typed while MQTT is off
- **WHEN** MQTT is off and the installer has typed a topic without saving
- **THEN** the page says to save first and then turn MQTT on, with no link

#### Scenario: Solar setting typed but not saved
- **WHEN** the installer chooses car first, no battery power source is stored, and nothing is saved yet
- **THEN** the Solar section says to save first and then open Measurements, with no link

### Requirement: The MQTT section says when no measurement is set up
When it opens and no measurement source is selected, the MQTT section SHALL say that no measurement is set up and name "Power limit received" as one to set up if the home automation sends it. When the sources cannot be read, it SHALL NOT say so.

#### Scenario: No topic stored
- **WHEN** the installer opens MQTT and no measurement source is selected, with no warning active
- **THEN** the page says that no measurement is set up, with a link to Measurements

#### Scenario: One topic stored
- **WHEN** the installer opens MQTT and only the grid power topic is stored
- **THEN** the page does not say it

### Requirement: The Vehicle section sets the sources
The Vehicle section SHALL offer to an installer four independent choices of disabled, MQTT or HTTP, each with its latest value and age or what is wrong in plain words, and one line that says what they are for. It SHALL offer the unit of the range only with a range source. A store refused for a topic SHALL be shown on its field. A store while load shedding is on SHALL warn as one of the measurement settings does, unless no measurement comes over MQTT.

#### Scenario: Nothing set
- **WHEN** the installer opens the section with no source set
- **THEN** four disabled source choices, one line and the help button are shown, and no unit

#### Scenario: Value not readable
- **WHEN** the latest message on the state of charge topic was `unavailable`
- **THEN** its row says that the value received is not a number

#### Scenario: Topic refused by the broker
- **WHEN** the broker refused the range topic
- **THEN** its row says that the broker does not allow this topic

#### Scenario: MQTT off
- **WHEN** a row requires MQTT and MQTT is not set up
- **THEN** the section says so and links to the MQTT section

### Requirement: The Charge screen shows the car's battery
While a vehicle is connected and the state of charge is available, or else the range, the Charge screen SHALL show it in place of the measured current, which SHALL stay in the details. A value older than 3600 s, or of unknown age, SHALL be marked as old. The details SHALL list the available vehicle values and the age. Without a vehicle source nothing about them SHALL be shown.

#### Scenario: Battery at sixty-two percent
- **WHEN** the state of charge is 62 % and a charge runs
- **THEN** the screen shows 62 %, and the details show 62 % and the measured current

#### Scenario: Old value
- **WHEN** the state of charge arrived 3 h ago
- **THEN** it is marked as old and the details say that it was updated 3 h ago

#### Scenario: Car unplugged
- **WHEN** the state of charge is available and no vehicle is connected
- **THEN** the screen shows the measured current, and the details still list the state of charge

#### Scenario: No vehicle topic
- **WHEN** `vehicle` is `null`
- **THEN** the screen and the details are those of a unit without vehicle data

#### Scenario: Remaining time not available
- **WHEN** the car's remaining time is `null`, also just after a new state
- **THEN** the details show no remaining time

#### Scenario: Smallest phone
- **WHEN** a vehicle limit is in force or reached at 360×640 in French with every warning
- **THEN** the screen does not scroll

### Requirement: Each field keeps one short line
Each field of the Measurements, MQTT, Load shedding and Solar sections SHALL have at most one explanation line, of at most 90 characters, in English and in French. The line SHALL say what to know to type the right value without Internet; the rest SHALL be in the help. Live values, states, warnings before a save, refusals, notices and lost settings SHALL stay whole.

#### Scenario: Measurements without help
- **WHEN** the installer opens Measurements without Internet
- **THEN** grid power says W or VA and not kW, car included, positive when taken from the grid; each current says A, car included; the voltage says V, optional, what the charger receives, for example 230 or 240 and not 120 or 400

#### Scenario: Received limit without help
- **WHEN** the installer unfolds "Power limit received" without Internet
- **THEN** with MQTT, its line says that it is optional, that it takes a topic and not a number, and that the value is in W or VA and sent as a retained message; with HTTP, that it is optional, in W or VA and sent once per change; and "Use retained values" says to leave it off even with a received limit

#### Scenario: Load shedding without help
- **WHEN** the installer turns load shedding on without Internet
- **THEN** each limit has its example and says what it counts, the delay before a value is too old gives its example, the wait says to keep 60 because a shorter one can push the house over the limit, and the choice for a stopped meter says to pause if in doubt

#### Scenario: Save without help
- **WHEN** load shedding is on and the installer opens MQTT or Measurements without Internet
- **THEN** the whole warning is shown before the save

#### Scenario: Solar settings without help
- **WHEN** the installer turns the solar option on without Internet
- **THEN** every line and notice of "The installer configures solar charging" is shown, and each "?" says that the help is on the Internet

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
- **THEN** the page offers the measurement rows with their sources and values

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
- **THEN** the page offers the four sources

#### Scenario: Open Light
- **WHEN** the installer opens Light and screen
- **THEN** the page offers the brightness, the brightness at rest, the delay before rest and the text of the screen

## ADDED Requirements

### Requirement: HTTP input guidance
Measurements and Vehicle SHALL show the endpoint, field name, unit and latest value or error with age for an HTTP selection. They SHALL explain where to issue the token and that null means unavailable. They SHALL ask for a topic only for MQTT. A row SHALL keep one short line; the rest is in the help. The retained option SHALL be marked as MQTT only. Both languages SHALL distinguish a silent HTTP sender from a disconnected broker.

#### Scenario: An HTTP meter without MQTT
- **WHEN** only HTTP supplies grid power and a report explicitly marks it unavailable
- **THEN** the row says the sender reported no value, shows the age and never asks to enable MQTT or supply a topic

#### Scenario: MQTT chosen without a topic
- **WHEN** the installer chooses MQTT for a row, leaves its topic empty and saves
- **THEN** the row is stored without a source and is shown as disabled

#### Scenario: From MQTT to HTTP
- **WHEN** the installer changes a row from MQTT to HTTP and saves
- **THEN** its topic is removed and no longer shown

#### Scenario: Saved without MQTT
- **WHEN** a save concerns HTTP sources only
- **THEN** the page does not say that Nova reconnects, and says that the values arrive with the next report

#### Scenario: Range changes
- **WHEN** the installer chooses HTTP and miles for range
- **THEN** the field shown is `range_mi` and the saved request includes `range` under `http_inputs` with an empty range topic

### Requirement: Manage the integration token on Access
Access SHALL display only token status until issuance, require the current PIN for issue, replacement or revocation and warn about plain HTTP, sender trust and interruptions before confirming. It SHALL show a new token once, allow copying, and discard it when dismissed, locked or navigated away. It SHALL never put it in a URL, browser storage or a diagnostic.

#### Scenario: Replacement
- **WHEN** the installer confirms replacement and leaves Access after copying the token
- **THEN** returning shows configured status only and the previous token is unusable

#### Scenario: Revocation warning
- **WHEN** the installer requests revocation
- **THEN** the warning explains that new reports will stop, readings will follow their normal lifetime and the last usable voltage and dynamic limit can remain in force
