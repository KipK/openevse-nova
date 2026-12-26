# Spec Delta

## MODIFIED Requirements

### Requirement: The session limit is set from the limit dialog
The limit control SHALL offer, beside permanent and temporary, a limit for this charge: a time or an energy, and a state of charge or a range, each of these two only while its value is available. For a time or an energy it SHALL say that it counts from now, or from plug-in when no vehicle is connected. It SHALL need no clock and no installer session. While a limit is in force it SHALL offer to remove it.

#### Scenario: Two hours
- **WHEN** the user chooses this charge, a time of 2 h, and confirms
- **THEN** the UI sends `duration_s: 7200` and shows the change pending until a state confirms it

#### Scenario: Clock not set
- **WHEN** `clock.state` is `unset`
- **THEN** the limit for this charge can still be set

#### Scenario: Smallest phone
- **WHEN** the dialog is open at 360×640 in French
- **THEN** nothing scrolls sideways and every target is at least 44 px

#### Scenario: Car without a value
- **WHEN** neither the state of charge nor the range is available
- **THEN** the dialog offers a time and an energy only, with no word about the car

#### Scenario: Eighty percent
- **WHEN** the state of charge is available and the user chooses this charge, battery, 80 %, and confirms
- **THEN** the UI sends `soc_pct: 80` and shows the change pending until a state confirms it

#### Scenario: Value lost while a limit is in force
- **WHEN** a limit of 80 % is in force and the state of charge is not available
- **THEN** the dialog shows the limit and offers to remove it, and offers no new limit by state of charge

#### Scenario: Lower target than the one reached
- **WHEN** a limit of 80 % is reached and the user confirms 70 %
- **THEN** the change is shown as done, and the screen still says that the charge stopped at 80 %

### Requirement: The Charge screen follows the session limit
While a limit is in force the Charge screen SHALL show what is used and what is left, in kWh or in hours and minutes; for a state of charge or a range it SHALL show the present value and the target. Once it is reached the banner SHALL say so in plain words, with the value, and SHALL NOT show a fault or a gate name.

#### Scenario: In progress
- **WHEN** `session_limit` is {"target_wh": 10000, "used_wh": 4200, "reached": false}
- **THEN** the screen shows 4.2 of 10 kWh

#### Scenario: Reached
- **WHEN** `reached` is true, with a target of 7200 s
- **THEN** the banner says that the charge stopped after 2 h as asked, and that unplugging the car removes the limit

#### Scenario: Set before plug-in
- **WHEN** a limit in time or energy is in force and no vehicle is connected
- **THEN** the screen says that it counts from plug-in

#### Scenario: No scrolling
- **WHEN** a limit is in progress or reached at 360×640 in French with every warning
- **THEN** the screen does not scroll

#### Scenario: State of charge
- **WHEN** a limit of 80 % is in force and the state of charge is 62 %
- **THEN** the screen shows 62 of 80 %

#### Scenario: State of charge lost
- **WHEN** a limit of 80 % is in force and the state of charge is not available
- **THEN** the screen shows the target of 80 % and no present value, and no warning

#### Scenario: Waiting for a new value
- **WHEN** a limit of 80 % is in force and not reached, the state of charge shown is 85 %, and no other reason holds the banner
- **THEN** one short line says that Nova waits for a new value from the car

#### Scenario: Eighty percent reached
- **WHEN** `reached` is true with a target of 80 %
- **THEN** the banner says that the charge stopped at 80 % as asked

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL offer the sections Schedule, Wi-Fi, Status, Installer, MQTT, Measurements, Vehicle, Load shedding, Solar and Developer, plus Home Assistant as a placeholder, and the History tab as a placeholder. A placeholder SHALL show only that it is planned, with no control and no sample data.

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
- **WHEN** the user opens Schedule without an installer session
- **THEN** the page offers the schedule option, not a placeholder and not a PIN

#### Scenario: Open Vehicle
- **WHEN** the installer opens Vehicle
- **THEN** the page offers the four topics, not a placeholder

## ADDED Requirements

### Requirement: The Vehicle section sets the topics
The Vehicle section SHALL offer to an installer the four topics, each with its latest value and age or what is wrong in plain words, and one line that says what they are for. It SHALL offer the unit of the range only with a range topic. A store refused for a topic SHALL be shown on its field. A store while load shedding is on SHALL warn as one of the measurement settings does.

#### Scenario: Nothing set
- **WHEN** the installer opens the section with no topic set
- **THEN** four empty fields, one line and the help button are shown, and no unit

#### Scenario: Value not readable
- **WHEN** the latest message on the state of charge topic was `unavailable`
- **THEN** its row says that the value received is not a number

#### Scenario: Topic refused by the broker
- **WHEN** the broker refused the range topic
- **THEN** its row says that the broker does not allow this topic

#### Scenario: MQTT off
- **WHEN** MQTT is not set up
- **THEN** the section says so and links to the MQTT section

### Requirement: The Charge screen shows the car's battery
While a vehicle is connected and the state of charge is available, or else the range, the Charge screen SHALL show it in place of the measured current, which SHALL stay in the details. A value older than 3600 s, or of unknown age, SHALL be marked as old. The details SHALL list the available vehicle values and the age. Without a vehicle topic nothing about them SHALL be shown.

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

#### Scenario: Smallest phone
- **WHEN** a vehicle limit is in force or reached at 360×640 in French with every warning
- **THEN** the screen does not scroll

### Requirement: Vehicle limits use the control of the other limits
A state of charge and a range SHALL be set with the same control as an energy: the value in large, − and + for 1 % or 10 km or mi, and a slider with a position every 5 % or 10 km or mi. A value set elsewhere SHALL be shown as it is.

#### Scenario: Fine step
- **WHEN** the state of charge shows 80 % and the user presses +
- **THEN** it shows 81 %

#### Scenario: Range in miles
- **WHEN** the range is available in miles and the user chooses a range
- **THEN** the control shows miles, from 10 to 1000

### Requirement: The state of charge offered stops at the car's limit
The highest state of charge the limit dialog offers SHALL be the car's own charge limit when the state has one of at least 1 %, and 100 % otherwise. A choice or a limit in force above it SHALL be shown and sent at the car's limit, also when that limit changes while the dialog is open. At that value one line SHALL say that it is set in the car. An asked state of charge SHALL be confirmed only at the lower of the value asked and the car's limit.

#### Scenario: Car that stops first
- **WHEN** the car's own limit is 80 % and a limit of 90 % is in force
- **THEN** the dialog shows 80 %, nothing goes higher, one line says that 80 % is set in the car, and Apply sends `soc_pct: 80`

#### Scenario: Car limit between two positions
- **WHEN** the car's own limit is 87 %
- **THEN** the slider ends with 80, 85 and 87 %, and the buttons stop at 87 %

#### Scenario: No car limit
- **WHEN** the state has no car limit, or one below 1 %
- **THEN** the state of charge goes up to 100 %, with no line about the car

#### Scenario: Car limit changes while the window is open
- **WHEN** the user has chosen 92 % and the car's limit becomes 90 %
- **THEN** the dialog shows 90 % at once, and a time chosen before is kept

#### Scenario: Value lowered by the charger
- **WHEN** 95 % is asked, the car's limit falls to 90 % and the state holds a limit of 90 %
- **THEN** the change is shown as done, and any other value is not
