## ADDED Requirements

### Requirement: The wait for a start is not a fault
While a car waits by `manual-start` the Charge screen SHALL say in both languages that charging starts with Start. It SHALL NOT count this wait among the other items, nor colour the state as a problem.

#### Scenario: Plain wait
- **WHEN** a car waits by `manual-start` and nothing else is closed
- **THEN** the screen shows that sentence, no "other items" and no warning colour

### Requirement: No start is offered without a car
While `closed_gates` holds `manual_start` and `vehicle_connected` is false, the Charge screen SHALL offer neither "Start" nor "Resume", with or without a user pause or a reached limit. An unknown presence (null) SHALL NOT remove them.

#### Scenario: No car to start
- **WHEN** `closed_gates` holds `manual_start` and `vehicle_connected` is false
- **THEN** no action is offered, and the screen says that charging starts with Start

#### Scenario: Paused without a car
- **WHEN** the same holds during a user pause
- **THEN** "Resume" is not offered

#### Scenario: Presence unknown
- **WHEN** `closed_gates` holds only `manual_start` and `vehicle_connected` is null
- **THEN** "Start" is offered

## MODIFIED Requirements

### Requirement: The main action matches the situation
The main button SHALL offer "Switch back to Normal" in Off, "Pause" while Nova requests charging with a vehicle connected, "Start without badge" while one awaits a badge with remote start on, "Resume" during a user pause, "Resume without limit" when the session limit is reached without such a pause, whatever else waits, "Start" awaiting a manual start, a countdown with "Stay paused" during an automatic resume, "Stay paused" while waiting for sun or a slot, else nothing: no clickable placeholder.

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
- **THEN** the screen says that the charge is paused until a resume, and offers "Resume"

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

#### Scenario: Waiting for a start
- **WHEN** a connected car waits by `manual-start` in mode Normal, with or without room left by load shedding
- **THEN** "Start" is offered and sends the resume command; with any further gate closed no action is offered

### Requirement: Wake options on the Vehicle page
The Vehicle page SHALL offer the two wake options and the option of `manual-start`, each as one switch with a short text: the first may help a vehicle that does not start after a pause; the second charges for 30 s at plug-in, also without sun or outside the slots; the third makes the car wait for Start in mode Normal. No text SHALL promise that a vehicle will wake. The switches SHALL NOT depend on MQTT.

#### Scenario: Turned on
- **WHEN** the installer turns a switch on and saves
- **THEN** the page shows it on, and does not ask for a restart

#### Scenario: MQTT not set
- **WHEN** MQTT is not set
- **THEN** the switches can still be changed and saved

### Requirement: Light settings
The page Light and screen, « Voyant et écran » in French, SHALL offer the brightness and the brightness at rest in %, and the time without a change before rest in whole minutes, each with a slider. It SHALL say that this time also applies to a screen written by Nova, and that the light goes to rest after it and comes back on a change or a fault. A save SHALL NOT ask for a restart.

#### Scenario: Light off at rest
- **WHEN** the user sets the brightness at rest to 0 %
- **THEN** the page says that the light goes off after the delay and comes back on a change or a fault

#### Scenario: Delay in minutes
- **WHEN** the user sets the delay to 5 minutes and saves
- **THEN** the document sent has `rest_delay_s` 300, and a stored delay of 90 s is shown as 2 minutes, without a decimal, and sent back as 90 when it is not touched

#### Scenario: Protected by default
- **WHEN** a user without a session opens Light and screen on a unit where nothing was chosen
- **THEN** the page shows the login, and its entry in the list has the padlock
