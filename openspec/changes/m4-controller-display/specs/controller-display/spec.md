## Purpose

Defines what Nova writes on the two-line display of the controller, which settings change it, and when the display is left to the controller.

## ADDED Requirements

### Requirement: Nova writes the display while it is in charge
With the option on, Nova SHALL take the display over after each sync and after each controller restart. With the option off, and before a planned restart, it SHALL give the display back to the controller. The option SHALL be off by default.

#### Scenario: Controller restart
- **WHEN** the controller restarts
- **THEN** Nova takes the display over again after the resync and writes both lines

#### Scenario: Option turned off
- **WHEN** the user leaves the display to the controller
- **THEN** the controller's own text is back without a restart

### Requirement: The first line gives the state
The first line SHALL give the state and its main figure: the permitted current without a charge, the measured current during one, the cause during a pause. While the current is lowered by temperature, it SHALL say so. A text SHALL never exceed 16 characters.

#### Scenario: Charging
- **WHEN** the charger charges at 15800 mA
- **THEN** the first line gives the charge and 15.8 A

#### Scenario: Waiting for the schedule
- **WHEN** the charge is paused until 22:00
- **THEN** the first line says that it waits for the schedule

#### Scenario: Longest texts
- **WHEN** every state, cause and extreme value is written in both languages
- **THEN** no line exceeds 16 characters

### Requirement: The second line gives details in turn
The second line SHALL show in turn, 4000 ms each, the details that are known: session energy, total energy, temperature, time, next start or end, state of charge, and address of the web page. A value that is unknown or stale SHALL be left out.

#### Scenario: No clock
- **WHEN** the time is unknown
- **THEN** no time and no next start are shown

#### Scenario: Access point
- **WHEN** Nova waits for its setup on its access point
- **THEN** the name of the access point and its address are shown, never its password

### Requirement: Faults are shown by the controller
During a controller fault, Nova SHALL write nothing on the display. When it ends, Nova SHALL write both lines again.

#### Scenario: Missing ground
- **WHEN** the controller enters a fault state
- **THEN** its own message is shown and stays readable until the fault ends

### Requirement: The backlight goes off at rest
After the backlight delay (0 to 3600 s, 0 for never) without a change, the backlight SHALL go off, except while charging or during a fault. A new state, a button press or a new warning SHALL light it again. Its colour SHALL follow the state.

#### Scenario: Nobody there
- **WHEN** the delay is 300 s and nothing changes for 300 s without a charge
- **THEN** the backlight goes off

#### Scenario: Vehicle plugged in
- **WHEN** a vehicle is plugged in while the backlight is off
- **THEN** it lights up with the colour of the new state

### Requirement: Clock format and language
Times SHALL be shown in the 24 or 12 hour format and texts in French or English, as set, in characters that the display has. Times SHALL use the time zone of the schedule; without one, no time SHALL be shown.

#### Scenario: 12 hours
- **WHEN** the format is 12 hours and it is 15:14 local time
- **THEN** the display gives 3.14 PM

#### Scenario: French text
- **WHEN** the language is French
- **THEN** texts have no accented character
