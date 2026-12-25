# Spec Delta

## ADDED Requirements

### Requirement: The session limit is set from the limit dialog
The limit control SHALL offer, beside permanent and temporary, a limit for this charge: a time or an energy. It SHALL say that it counts from now, or from plug-in when no vehicle is connected. It SHALL need no clock and no installer session. While a limit is in force it SHALL offer to remove it.

#### Scenario: Two hours
- **WHEN** the user chooses this charge, a time of 2 h, and confirms
- **THEN** the UI sends `duration_s: 7200` and shows the change pending until a state confirms it

#### Scenario: Clock not set
- **WHEN** `clock.state` is `unset`
- **THEN** the limit for this charge can still be set

#### Scenario: Smallest phone
- **WHEN** the dialog is open at 360×640 in French
- **THEN** nothing scrolls sideways and every target is at least 44 px

### Requirement: One control sets every value of a limit
The current, the duration and the energy of a limit SHALL be set with the same control: the value in large, − and + for one fine step (1 A, 5 min, 1 kWh), and a slider. The slider of a duration, 5 min to 24 h, SHALL have its positions closer together in time for short durations than for long ones; the one of an energy, 1 to 200 kWh, SHALL have one every 5 kWh. A value set elsewhere SHALL be shown as it is.

#### Scenario: Long duration in one gesture
- **WHEN** the user moves the slider of a duration from one end to the other
- **THEN** it goes from 5 min to 24 h, by 5 min at the start and by 4 h at the end

#### Scenario: Fine step
- **WHEN** the duration shows 2 h and the user presses +
- **THEN** it shows 2 h 05

#### Scenario: Value set elsewhere
- **WHEN** the session limit in force is 7000 Wh and the dialog opens on this charge
- **THEN** it shows 7 kWh, and the slider stands at its 5 kWh position

#### Scenario: Temporary limit
- **WHEN** the user chooses temporary at 360×640 in French
- **THEN** the current and the duration are set with this control, one above the other, and nothing scrolls sideways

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
Every duration SHALL be shown as `m:ss` below one hour and `h:mm:ss` from one hour, in every screen and language, except the time of a session limit, its used part and its rest, and the duration chosen for a limit: they SHALL be shown in hours and minutes, as "45 min", "2 h" or "1 h 10".

#### Scenario: Long session
- **WHEN** `energy.session_charge_time_s` is 6120
- **THEN** the charging time reads `1:42:00`

#### Scenario: Time of a session limit
- **WHEN** a session limit of 7200 s has 4210 s counted
- **THEN** the screen shows "1 h 10 of 2 h" and "50 min left"

### Requirement: Only charge commands stop while the controller cannot be reached
The charge commands are the mode, pause and resume, the permanent, temporary and session limits and their removal. While the controller link is not up or Nova is stalled, the UI SHALL disable only them and SHALL keep the installer actions available (login and PIN, installer limits and commissioning, Wi-Fi and system settings, access-point password, restart, factory reset, firmware update), each under its server-side guards.

#### Scenario: Installer actions during a link loss
- **WHEN** the state reports `link: down` and an installer is logged in
- **THEN** restart, firmware update, factory reset, Wi-Fi and system settings and the installer limits stay enabled, while mode, pause, resume and the limit controls are disabled

#### Scenario: Commissioning during a link loss
- **WHEN** an installer sets the installer maximum while the state reports `link: down` and the request answers 200
- **THEN** the UI says the value is saved and will be used when the controller answers again, and the Charge screen still shows no current figure
