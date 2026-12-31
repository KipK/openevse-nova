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
The second line SHALL show in turn, 4000 ms each, the details that are known: the energy of the session once above 0, the next start or end of the schedule if it is less than 24 h away and the schedule decides it, and the address of the web page. With one detail it SHALL stay, with none the line SHALL be empty. While the backlight is off, the turn SHALL stop. From 2 s of a recovery hold to the end of the gesture it SHALL show the prompt of the stage instead.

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

#### Scenario: Choosing recovery
- **WHEN** Nova writes the display and a recovery hold reaches 2 s, then 10 s, then awaits confirmation
- **THEN** unless a display command just failed, within 3000 ms of each stage that lasts the line says to release for Wi-Fi, to release to arm the reset, then to confirm it, in the chosen language with the backlight on, and the details are back within 3000 ms of the end

#### Scenario: Fault during the prompt
- **WHEN** the controller reports a fault while a recovery prompt is shown
- **THEN** the controller takes the display as usual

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
While Nova writes the display, its backlight SHALL have the colour that `status-led` gives to the state. It SHALL be off while the LEDs rest, after the same delay and with the same wake events, except during a charge, while the addition of a badge is shown, or when the installer chose that the screen stays lit. The brightness settings and the blinking of the LEDs SHALL NOT apply to it.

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

#### Scenario: Badge added at night
- **WHEN** the backlight is off and the installer starts the addition of a badge
- **THEN** the backlight is lit within 3000 ms and stays so until the end of the addition is no longer shown

### Requirement: The RFID pause is named
When Nova writes the display, the first line SHALL distinguish a badge wait from an access failure ahead of an automatic wait for sun or schedule. Existing fault, temperature, Off and user pause indications SHALL keep precedence. The second line SHALL keep its normal rotation, except for a recovery prompt. A tap SHALL wake the backlight with the LEDs.

#### Scenario: Waiting for two things
- **WHEN** RFID and schedule alone hold the pause
- **THEN** the first line asks for a badge in the chosen language and the paused colour is violet

#### Scenario: Reader missing
- **WHEN** the reader fails while the badge prompt is shown
- **THEN** the first line reports an RFID error in place of the prompt

#### Scenario: Reader lost during a charge
- **WHEN** the reader fails during an authorized charge
- **THEN** the display keeps showing the charge

#### Scenario: Controller fault
- **WHEN** the controller reports a fault during the badge wait
- **THEN** the controller owns the display and the LEDs show steady red

#### Scenario: No phone at the charger
- **WHEN** the driver taps to start during minimum off time and then taps again to cancel
- **THEN** the Nova display shows the pending start and then the badge prompt, with no network needed

#### Scenario: Unknown badge at the charger
- **WHEN** Nova is showing the badge prompt and an unknown badge is presented
- **THEN** the first line says the badge is unknown for 5 s unless superseded by a new tap or a higher priority state, then returns to the prompt

### Requirement: The addition of a badge is followed at the charger
While Nova writes the display and an addition waits for its badge, the first line SHALL ask for the badge to add, in place of the state. Once the addition ends, it SHALL say for 5 s, or until the next tap if sooner, whether the badge was added, was stored before or was not added. A controller fault and an unknown or stale state SHALL keep precedence. No name and no badge number SHALL be shown.

#### Scenario: Badge added
- **WHEN** the installer starts an addition and presents a new badge
- **THEN** the first line asks for the badge within 3000 ms, unless a display command just failed, says that the badge is added only once it is stored, and gives the state again after 5 s

#### Scenario: Badge tried at once
- **WHEN** a badge is presented less than 5 s after an addition ended
- **THEN** the first line shows the effect of that tap, not the end of the addition

#### Scenario: Badge stored before
- **WHEN** a badge that is already stored is presented during an addition
- **THEN** the first line says for 5 s that it is already stored

#### Scenario: Badge not added
- **WHEN** nobody presents a badge for 60 s, the reader or the store fails, or the badge cannot be stored
- **THEN** the first line says for 5 s that no badge was added

#### Scenario: Addition cancelled
- **WHEN** a page cancels the addition
- **THEN** the first line gives the state again within 3000 ms, unless a display command just failed

### Requirement: The wait for a start is named
When Nova writes the display and `manual-start` holds the charge, the first line SHALL be `Press Start`, or `Attend Demarrer` in French; without a car it SHALL be the one shown without `manual-start`: the cause that holds the current, else the one of a free charger. A fault, the temperature, Off, a user pause, an update and a cause that needs the web page SHALL come before it; a reached limit and a lack of current SHALL come after it.

#### Scenario: Car waiting
- **WHEN** a car waits by `manual-start`
- **THEN** within 3000 ms the first line is `Press Start`

#### Scenario: No car
- **WHEN** `manual-start` alone holds the charge and a fresh reading shows no car
- **THEN** the first line is `Ready` with the permitted current, or `Libre` in French

#### Scenario: No car and no room
- **WHEN** a fresh reading shows no car, and load shedding leaves less than 6000 mA
- **THEN** the first line is `Home power high`, or `Delestage` in French

#### Scenario: Started without room
- **WHEN** the start is given while load shedding holds the charge
- **THEN** the first line names the house power, no longer the start
