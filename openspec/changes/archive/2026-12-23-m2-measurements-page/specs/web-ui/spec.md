# Spec Delta

## ADDED Requirements

### Requirement: The installer configures measurements
The Measurements section SHALL offer one row per measurement, with its name, what it is for, its topic and its latest value, and the option "Use retained values" below the rows. One save SHALL store them all. It SHALL ask for the PIN like the other installer pages without an installer session, and SHALL offer no choice of source while MQTT is the only one.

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
Grid power, the voltage, every measurement that a limit of load shedding needs and every measurement whose topic is stored SHALL be shown unfolded. The others SHALL be folded under one line that names them. On a single-phase unit the L1 row SHALL be named as the phase the charger is on, and L2 or L3 SHALL appear only while its topic is stored, so that it can be cleared.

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

### Requirement: Each measurement row says what it is for
A row SHALL always say its unit and when it is needed, whether load shedding is on or off: grid power for a power limit, a current for a current limit and otherwise to be left empty, the voltage and the received power limit optional. It SHALL be marked as used by load shedding while a stored limit needs it.

#### Scenario: Grid power needed
- **WHEN** load shedding is on with a power limit
- **THEN** the grid power row is marked as used by load shedding

#### Scenario: Required and optional topics
- **WHEN** the installer opens Measurements with load shedding off
- **THEN** the grid power row says that it is needed for a power limit, each current row that it is needed for a current limit and stays empty otherwise, and the voltage row that it is optional

#### Scenario: Power limit row
- **WHEN** the installer unfolds the other measurements
- **THEN** the row is named "Power limit received" and says that the value comes from a topic, so that nobody types a limit in it

#### Scenario: Voltage not set
- **WHEN** no voltage topic is stored
- **THEN** the voltage row is marked optional and says that Nova uses the voltage set by the installer

### Requirement: The voltage row names both of its uses
The voltage row SHALL say that it takes the voltage of one phase at the charger, with the usual value in Europe and in the US, and that the energy count and the power limit of load shedding both use it.

#### Scenario: Voltage used by the power limit
- **WHEN** load shedding is on with a power limit of 9000 W and the installer opens Measurements
- **THEN** the voltage row says that the power limit uses this voltage too, because with the house at 3000 W the car may take 26 A at 230 V but 50 A if the topic sends 120 V

### Requirement: The received power limit row says when it applies
The row "Power limit received" SHALL say that the value can only lower the power limit of load shedding, that it should be sent retained, that a save or a restart forgets it, and that the limit of the Load shedding section applies until a value arrives.

#### Scenario: Limit forgotten by a save
- **WHEN** a limit of 4000 W was received live, the configured limit is 9000 W, and the installer saves either section
- **THEN** the row says that nothing arrived yet and that the power limit of Load shedding applies, until the limit is received again

#### Scenario: Retained limit with the option off
- **WHEN** "use retained values" is off and the broker holds a retained power limit
- **THEN** the row shows that limit after the save, marked as retained

### Requirement: Measurement rows show live values or what is wrong
Each row SHALL show its latest value, or why it is refused, with its age, or that it is not set up or that nothing arrived yet. It SHALL mark a retained value, and a value that load shedding reports as too old or refuses. The page SHALL say when MQTT is off or not connected, with a link to it. It SHALL read the values when it opens and refresh them while it stays visible, at most every 5 s.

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
- **WHEN** `mqtt_state` is `backoff`
- **THEN** the page says that no new value arrives because Nova is not connected to the broker, with a link to MQTT

### Requirement: Grid power is shown with its direction
The grid power row SHALL say in words whether the house takes power from the grid or sends power to it, with the power as a positive number, and SHALL say how to correct a reversed sign and that a value about 1000 times too small means that the meter sends kW.

#### Scenario: Import
- **WHEN** the grid power reading is 1240000 mW
- **THEN** the row says that the house takes 1240 W from the grid

#### Scenario: Export
- **WHEN** the grid power reading is -800000 mW
- **THEN** the row says that the house sends 800 W to the grid, with no minus sign

#### Scenario: Zero
- **WHEN** the grid power reading is 0
- **THEN** the row shows 0 W with no direction

#### Scenario: Meter that sends kW
- **WHEN** the topic receives 1.24 for a house that takes 1240 W
- **THEN** the row says that the house takes about 1 W, and its hint says to convert kW to W

### Requirement: Saving MQTT or measurement settings warns while load shedding is on
While load shedding is on, the MQTT section and the Measurements section SHALL each warn, before saving, that charging pauses or drops to 6 A until two new meter values arrive, which can take more than a minute, and that it stays so without MQTT or without a topic that load shedding needs.

#### Scenario: Save with shedding on
- **WHEN** load shedding is on and the installer opens the MQTT or the Measurements section
- **THEN** the warning is shown beside the save button

#### Scenario: Save that removes a needed topic
- **WHEN** load shedding is on with a power limit and the installer clears the grid power topic, or turns MQTT off
- **THEN** the warning shown before the save says that charging stays paused or at 6 A without it

### Requirement: Links between the settings pages never drop unsaved edits
While a form of the MQTT, Measurements or Load shedding section holds an unsaved edit, the section SHALL show, in place of each link to MQTT or Measurements, that the installer must save first. In Load shedding it SHALL add that charging pauses or drops to 6 A until the values arrive.

#### Scenario: Limit typed but not saved
- **WHEN** the installer types a current limit, no current topic is stored, and nothing is saved yet
- **THEN** the page says to save first and then set the current in Measurements, with no link

#### Scenario: Limit saved
- **WHEN** that current limit is then saved
- **THEN** the link to Measurements is shown, and the current rows it opens are unfolded and marked as used by load shedding

#### Scenario: Topic typed while MQTT is off
- **WHEN** MQTT is off and the installer has typed a topic without saving
- **THEN** the page says to save first and then turn MQTT on, with no link

### Requirement: A save after lost settings points to the other page
Once the web UI has seen the warning `mqtt_config_unreadable` become active, the MQTT and the Measurements section SHALL each say that its settings were lost, until a save of that section is confirmed, even if the warning ends before. After a save, the page SHALL link to the other section while that one is still lost. While the measurements are lost, every measurement row SHALL be unfolded and the notice SHALL name "Power limit received".

#### Scenario: Connection saved after a damaged record
- **WHEN** the warning is active and the installer saves the MQTT section
- **THEN** the page says that the measurement topics were lost too, with a link to Measurements

#### Scenario: Measurements saved after a damaged record
- **WHEN** the warning is active and the installer saves the Measurements section
- **THEN** the page says that the MQTT settings were lost too, with a link to MQTT

#### Scenario: Only grid power typed again
- **WHEN** the record was damaged, the installer saved the MQTT section, and opens Measurements to type the grid power topic
- **THEN** the "Power limit received" row is unfolded and the notice names it, before the save

#### Scenario: Answer of the save lost
- **WHEN** the warning is active, the MQTT section is saved, and the answer to the PUT never arrives
- **THEN** both sections still say that their settings were lost, although the warning has ended

#### Scenario: Ordinary save
- **WHEN** the warning was never active and the installer saves either section
- **THEN** the page says nothing about lost settings

### Requirement: The MQTT section says when no measurement is set up
When it opens and every measurement topic is empty, the MQTT section SHALL say that no measurement is set up and name "Power limit received" as one to set up if the home automation sends it. When the topics cannot be read, it SHALL NOT say so.

#### Scenario: No topic stored
- **WHEN** the installer opens MQTT and every topic is empty, with no warning active
- **THEN** the page says that no measurement is set up, with a link to Measurements

#### Scenario: One topic stored
- **WHEN** the installer opens MQTT and only the grid power topic is stored
- **THEN** the page does not say it

### Requirement: The installer configures the MQTT connection
The MQTT section SHALL offer the installer the MQTT connection settings and no measurement topic, and SHALL ask for the PIN like the other installer pages without an installer session. The password field SHALL never be filled from the device: it SHALL show only whether a password is set, and SHALL send a password only when the installer typed one or chose to clear it.

#### Scenario: Password left untouched
- **WHEN** the installer changes the host and saves without touching the password field
- **THEN** the PUT carries no `password` field

#### Scenario: Refused by validation
- **WHEN** a PUT is answered 422 naming the host
- **THEN** the host field is marked with the reason and the other fields keep their input

#### Scenario: Base topic refused
- **WHEN** a PUT is answered 422 naming `base_topic`
- **THEN** the base topic field is marked with a reason that says measurement topics must not be under it

### Requirement: The MQTT section shows only the connection
The MQTT section SHALL show the connection status with its state, the last error and the counts of ignored messages, and SHALL link to Measurements for the values. It SHALL read the status when the section opens and refresh it while the section stays visible, at most every 5 s.

#### Scenario: Connection refused
- **WHEN** the status holds the last error `refused_auth`
- **THEN** the page says that the broker refused the user or password

#### Scenario: Values elsewhere
- **WHEN** the installer opens MQTT
- **THEN** no measurement value is shown, and a link opens Measurements

## MODIFIED Requirements

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL offer the sections Wi-Fi, Status, Installer, MQTT, Measurements, Load shedding and Developer, plus Home Assistant and Solar as placeholders, and the History tab as a placeholder. A placeholder SHALL show only that it is planned, with no control and no sample data.

#### Scenario: Open a planned section
- **WHEN** the user opens Solar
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

### Requirement: The installer configures load shedding
While load shedding is on, the Load shedding section SHALL offer the installer the shedding settings, each with a one-line explanation and an example, and SHALL ask for the PIN like the other installer pages without an installer session. It SHALL say which measurements each limit needs and show when one is missing.

#### Scenario: Power limit without a power topic
- **WHEN** a power limit is set and no grid power topic is configured
- **THEN** the page says that the power limit needs the grid power, with a link to Measurements once the limit is saved

#### Scenario: Current limit on one phase
- **WHEN** the installer phase count is 1
- **THEN** the text beside the current limit says that it is for a meter that gives amps but no power, and on three phases that it keeps each phase from being overloaded

#### Scenario: Refused by validation
- **WHEN** a PUT is answered 422 naming `refresh_delay_s`
- **THEN** the refresh delay field is marked with the reason and the other fields keep their input

## REMOVED Requirements

### Requirement: The installer configures MQTT
**Reason**: The topics and "Use retained values" leave the MQTT section.
**Migration**: "The installer configures the MQTT connection" keeps the rest; "The installer configures measurements" takes what left.

### Requirement: The MQTT section shows the connection
**Reason**: The readings leave the MQTT section.
**Migration**: "The MQTT section shows only the connection" keeps the rest; "Measurement rows show live values or what is wrong" takes the readings.

### Requirement: The MQTT section names the shedding topics plainly
**Reason**: The topics leave the MQTT section. The Measurements section names them.
**Migration**: "Useful measurement rows come first", "Each measurement row says what it is for" and "Saving MQTT or measurement settings warns while load shedding is on" carry the same rules.
