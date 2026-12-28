# controller-display Specification

## Purpose

Defines what Nova writes on the two-line display of the controller, how its backlight rests, and when the display is left to the controller.

## Requirements

### Requirement: The display is Nova's or the controller's
With a language chosen and a controller known to be of version 8.2 or later, Nova SHALL take the display after each sync. Otherwise it SHALL give it back after each sync, and at once when the choice changes. By default the controller SHALL write its display. The times of this capability hold while the link is synced, no menu of the controller is open and no display command failed in the last 10 s.

#### Scenario: Controller restart
- **WHEN** the controller restarts with a language chosen
- **THEN** after the resync Nova takes the display again and writes both lines

#### Scenario: Turned off
- **WHEN** the installer chooses the charger's own text
- **THEN** the controller's own text is back within 3000 ms, unless a display command just failed, without a restart

#### Scenario: Controller too old
- **WHEN** a language is chosen with a controller of version 8.1.1
- **THEN** the controller goes on writing its display, and the choice stays stored

#### Scenario: Text no longer made
- **WHEN** the part of Nova that makes the text gives none for 10 s
- **THEN** the controller has its display back

#### Scenario: Update from another firmware
- **WHEN** Nova starts with the default on a controller whose display the previous firmware had taken
- **THEN** the controller writes its display again after the first sync

### Requirement: The first line gives the state
The first line SHALL give the state with its main figure: the permitted current without a charge, the measured current during one. During a pause it SHALL give the cause; one that lasts until a resume SHALL come before one that ends by itself. While the temperature lowers the current, it SHALL say so in place of the state, with the current applied. A new state SHALL be shown within 3000 ms; a figure SHALL change at most every 4000 ms.

#### Scenario: Charging
- **WHEN** the charger charges at 15800 mA
- **THEN** the first line is `Charging  15.8 A`, or `En charge 15,8 A` in French

#### Scenario: Waiting for the schedule
- **WHEN** the charge is paused by the schedule
- **THEN** the first line says that it waits for the schedule, not that it is paused

#### Scenario: Paused by the user
- **WHEN** the user pauses the charge
- **THEN** within 3000 ms, unless a display command just failed, the first line says paused, without any character left of the text before

#### Scenario: Hot charger
- **WHEN** the controller lowers the current to 12 A because of its temperature
- **THEN** the first line says that the charger is hot and gives 12 A

#### Scenario: State not known
- **WHEN** the link is synced and the published state is unknown or more than 1000 ms old
- **THEN** the first line says that the state is unknown, never the last state

#### Scenario: Link down
- **WHEN** the link goes down while Nova writes the display
- **THEN** nothing is written, the last text and backlight stay, and both lines are written again after the next sync

#### Scenario: Measured current missing
- **WHEN** the charger charges and the measured current is unknown or stale
- **THEN** the first line says that it charges, without a figure

### Requirement: The second line gives details in turn
The second line SHALL show in turn, 4000 ms each, the details that are known: the energy of the session once above 0, the next start or end of the schedule if it is less than 24 h away and the schedule decides it, and the address of the web page. With one detail it SHALL stay, with none the line SHALL be empty. While the backlight is off, the turn SHALL stop.

#### Scenario: Schedule off or time unknown
- **WHEN** the schedule is off or Nova does not know the time
- **THEN** no start and no end are shown

#### Scenario: Start that would not happen
- **WHEN** a Boost runs, a session limit is reached, the vehicle plugged in has reached the goal of the schedule, the charger is disabled, or a pause lasts until a resume
- **THEN** no start and no end are shown

#### Scenario: Home network lost
- **WHEN** the home network is lost
- **THEN** its address is no longer shown; while the access point of Nova is up, `192.168.4.1` is

#### Scenario: Nobody there
- **WHEN** the backlight is off and nothing changes
- **THEN** the second line does not change

### Requirement: Texts fit the display
Every line SHALL have at most 16 characters, all printable ASCII, in the language chosen, whatever the state and the values. Times SHALL be local, on 24 hours.

#### Scenario: Longest texts
- **WHEN** every state, cause and extreme value is written in both languages
- **THEN** no line exceeds 16 characters

#### Scenario: French text
- **WHEN** the language is French
- **THEN** no text has an accented character

### Requirement: Faults are shown by the controller
During a controller fault, the failed self-test included, the display SHALL be the controller's. When it ends, Nova SHALL write both lines again.

#### Scenario: Missing ground
- **WHEN** the controller enters a fault state
- **THEN** its own message is shown and stays readable until the fault ends

### Requirement: The backlight rests with the LEDs
While Nova writes the display, its backlight SHALL have the colour that `status-led` gives to the state. It SHALL be off while the LEDs rest, after the same delay and with the same wake events, except during a charge or when the installer chose that the screen stays lit. The brightness settings and the blinking of the LEDs SHALL NOT apply to it.

#### Scenario: Nobody there
- **WHEN** the rest delay is 60 s and nothing changes for 60 s without a charge
- **THEN** the backlight is off and the text stays

#### Scenario: Vehicle plugged in
- **WHEN** a vehicle is plugged in while the backlight is off
- **THEN** it lights up with the colour of the new state within 3000 ms, unless a display command just failed

#### Scenario: Long charge
- **WHEN** a charge goes on for 8 h without a change
- **THEN** the backlight stays on until the charge ends, then goes off after the delay

#### Scenario: Paused with a vehicle
- **WHEN** a charge is paused with a vehicle connected
- **THEN** the backlight is violet, as the LEDs are

#### Scenario: Screen that stays lit
- **WHEN** the installer chose that the screen stays lit and nothing changes for 1 h without a charge
- **THEN** the LEDs rest, the backlight keeps the colour of the state, and the details go on in turn
