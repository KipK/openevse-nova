# Spec Delta

## ADDED Requirements

### Requirement: The session limit is set from the limit dialog
The limit control SHALL offer, beside permanent and temporary, a limit for this charge: a time in steps of 30 min or an energy in steps of 1 kWh. It SHALL say that it counts from now, or from plug-in when no vehicle is connected. It SHALL need no clock and no installer session. While a limit is in force it SHALL offer to remove it.

#### Scenario: Two hours
- **WHEN** the user chooses this charge, a time of 2 h, and confirms
- **THEN** the UI sends `duration_s: 7200` and shows the change pending until a state confirms it

#### Scenario: Clock not set
- **WHEN** `clock.state` is `unset`
- **THEN** the limit for this charge can still be set

#### Scenario: Smallest phone
- **WHEN** the dialog is open at 360×640 in French
- **THEN** nothing scrolls sideways and every target is at least 44 px

### Requirement: The Charge screen follows the session limit
While a limit is in force the Charge screen SHALL show what is used and what is left, in kWh or in hours and minutes. Once it is reached the banner SHALL say so in plain words, with the value, and SHALL NOT show a fault or a gate name.

#### Scenario: In progress
- **WHEN** `session_limit` is {"target_wh": 10000, "used_wh": 4200, "reached": false}
- **THEN** the screen shows 4.2 of 10 kWh

#### Scenario: Reached
- **WHEN** `reached` is true, with a target of 7200 s
- **THEN** the banner says that the charge stopped after 2 h as asked, and that unplugging the car removes the limit

#### Scenario: Set before plug-in
- **WHEN** a limit is in force and no vehicle is connected
- **THEN** the screen says that it counts from plug-in

#### Scenario: No scrolling
- **WHEN** a limit is in progress or reached at 360×640 in French with every warning
- **THEN** the screen does not scroll

### Requirement: The session limit has a help text
The limit for this charge SHALL have one help text, in English and French, that says what counts, what ends the limit, and that the car may stop earlier by itself.

#### Scenario: Help
- **WHEN** the user presses "?" beside the limit for this charge with the UI in French
- **THEN** a window shows the French text of that topic

## MODIFIED Requirements

### Requirement: The main action matches the situation
The main button SHALL offer "Switch back to Normal" in mode Off, "Pause" while Nova requests charging with a vehicle connected, "Resume" when paused by the user or externally, "Resume without limit" when the session limit is reached with no user pause and no external stop, whatever else is awaited, a countdown with "Stay paused" during an automatic resume, "Stay paused" while the charge waits for the sun, and SHALL be hidden when no action applies. It SHALL never be a clickable placeholder.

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

#### Scenario: Session limit reached
- **WHEN** the closed gates are only `session_limit` and a vehicle is connected
- **THEN** "Resume without limit" is offered and sends the resume command

#### Scenario: Session limit reached at night in mode Solar
- **WHEN** the session limit is reached in mode Solar and there is no sun either
- **THEN** "Resume without limit" is offered, not "Stay paused"

### Requirement: Durations use one format
Every duration SHALL be shown as `m:ss` below one hour and `h:mm:ss` from one hour, in every screen and language, except the time of a session limit, which the user sets in steps of 30 min: it, its used part and its rest SHALL be shown in hours and minutes, as "45 min", "2 h" or "1 h 10".

#### Scenario: Long session
- **WHEN** `energy.session_charge_time_s` is 6120
- **THEN** the charging time reads `1:42:00`

#### Scenario: Time of a session limit
- **WHEN** a session limit of 7200 s has 4210 s counted
- **THEN** the screen shows "1 h 10 of 2 h" and "50 min left"
