# Spec Delta

## ADDED Requirements

### Requirement: The schedule is an option
Settings SHALL offer a Schedule section, without an installer session. While the schedule is off it SHALL show only its switch, one line saying what it does, and "Clear the schedule" as long as a slot, a goal, the sun option or a zone is stored; the mode selector SHALL NOT offer Scheduled. "Clear the schedule" SHALL, once confirmed, put every field back to its default in one request, with the switch on or off.

#### Scenario: First visit
- **WHEN** the user opens Schedule on a unit that never used it
- **THEN** only the switch and its line are shown

#### Scenario: Turned on
- **WHEN** the user turns it on, saves one slot, and goes back to the Charge screen
- **THEN** the mode selector offers Scheduled

#### Scenario: Turned off in mode Scheduled
- **WHEN** the mode is Scheduled and the user turns the switch off, or presses "Clear the schedule"
- **THEN** the page says to choose another mode first, and nothing is sent

#### Scenario: Cleared while off
- **WHEN** the schedule is off with two slots, a goal and a zone stored, the mode is Off, and the user presses "Clear the schedule" and confirms
- **THEN** one request puts the default document, and the action is gone once it is accepted

#### Scenario: Clearing asks first
- **WHEN** the user presses "Clear the schedule", then cancels
- **THEN** the question named what would be lost, no request is sent, and every field is unchanged

#### Scenario: Way back to an older version
- **WHEN** a car waits by a pause of Nova's in mode Scheduled, and the user follows the guide: mode Off, remove the session limit, "Clear the schedule", one minute without "Settings not saved"
- **THEN** no `$FE` is sent at any step, and the stored record is in the format of the target image, in mode Off

#### Scenario: Schedule off in mode Scheduled
- **WHEN** a state shows mode `scheduled` with `schedule.enabled` false
- **THEN** the Charge screen says that the schedule is off and that another mode must be chosen, and offers the other modes

### Requirement: The Schedule page edits slots in plain words
The page SHALL edit up to 6 slots with days, start and end, and say when a slot ends the next day. It SHALL offer the goal in kWh, set with the control of the limit dialog, and the sun option only while solar charging is on. It SHALL use the shared form, save and leave rules of the other settings pages.

#### Scenario: Overnight slot
- **WHEN** the user types 22:00 and 06:00
- **THEN** the slot says that it ends the next day

#### Scenario: Slot without a day
- **WHEN** the user removes the last day of a slot
- **THEN** the page says to choose a day, and Save is not offered

#### Scenario: Smallest phone
- **WHEN** the page is shown with 6 slots at 360×640 in French
- **THEN** nothing scrolls sideways and every target is at least 44 px

### Requirement: The time zone is proposed by the browser
The page SHALL offer the time zones that the browser knows, with the stored one selected, or the browser's own when none is stored. It SHALL work out the summer time rule itself and check it against the browser's own times for three years. It SHALL show the charger's local time, or that the charger does not know the time yet, where it asks for it, and that the slots wait.

#### Scenario: First use in France
- **WHEN** a phone set to Paris opens the page for the first time
- **THEN** Europe/Paris is selected and saving stores +60 min, summer time +120 min, from the last Sunday of March at 02:00 to the last Sunday of October at 03:00

#### Scenario: Check by eye
- **WHEN** the zone is stored and the clock is set
- **THEN** the page shows the charger's day and time in that zone, from the state

#### Scenario: Zone with irregular changes
- **WHEN** the chosen zone changes its time by no rule that repeats each year
- **THEN** the page stores the present offset without summer time and says that the user must save again after each change

#### Scenario: Time unknown
- **WHEN** `clock.state` is `unset`
- **THEN** the page says that the charger asks the time server set on the Installer page, and that without one the slots do not start; it does not say that the Internet is missing or that waiting is enough

### Requirement: Boost is one tap away when it helps
In modes Solar and Scheduled the Charge screen SHALL offer Boost beside the main action, for a duration or until unplugged, and one line: charge now, without waiting for the sun or the hours. While one runs it SHALL show the time left, or that it lasts until unplug, and "Stop the Boost". While a session limit is reached, the choice SHALL say that the charge goes on without that limit. It SHALL NOT be offered in modes Normal and Off.

#### Scenario: Start
- **WHEN** the user chooses Boost, then 2 h
- **THEN** the UI sends `duration_s: 7200` and shows the change pending until a state confirms it

#### Scenario: Running
- **WHEN** `boost` is {"left_s": 5400}
- **THEN** the screen shows "1 h 30 left" and offers to stop the Boost

#### Scenario: Choice with a session limit reached
- **WHEN** the session limit is reached in mode Solar, no Boost runs, and the user opens the Boost choice
- **THEN** it says "charge now, without the session limit"

#### Scenario: Session limit reached during a Boost
- **WHEN** a Boost runs and the closed gates are only `session_limit`
- **THEN** the screen shows the time left of the Boost, says that the session limit is reached, and offers "Resume without limit"

#### Scenario: Smallest phone
- **WHEN** Boost, the main action and four modes are shown at 360×640 in French with every warning
- **THEN** the screen does not scroll

### Requirement: The Charge screen says what the schedule decides
In mode Scheduled the banner SHALL say in plain words what decides: charging until the end of the slot, waiting for the next slot with its day and time, goal reached with its value, or time unknown. With the goal reached it SHALL announce no slot. When the sun decides, the texts of mode Solar SHALL apply. When another cap or pause decides, the banner SHALL name that one.

#### Scenario: Waiting
- **WHEN** `in_slot` is false and the closed gates are only `schedule`
- **THEN** the banner says that charging starts at 22:00, that Boost charges now, and does not name a gate

#### Scenario: Tomorrow or later
- **WHEN** `next_minute` is more than 1440 above `now_minute`
- **THEN** the banner gives its day

#### Scenario: Slot in the repeated hour
- **WHEN** `now_minute` is 8815, `next_minute` is 8770 and `in_slot` is false
- **THEN** the banner says that charging starts at 02:10, without a day

#### Scenario: Time unknown
- **WHEN** `in_slot` is null and the closed gates are only `schedule`
- **THEN** the banner says that the charger does not know the time yet, and that Boost charges now

#### Scenario: Goal reached
- **WHEN** `goal_reached` is true in mode Scheduled and the charge is paused for the schedule
- **THEN** the banner says that the goal of 15 kWh is reached, and gives no time of a next slot

#### Scenario: Goal reached and the sun decides
- **WHEN** `goal_reached` is true in mode Scheduled and `solar.state` is `waiting`, `in_slot` true or false
- **THEN** the banner says that the goal is reached and that only the sun can go on charging, and gives no time of a next slot

### Requirement: Schedule and Boost texts are written for non-technical users
Every text of the schedule, the time zone and Boost SHALL exist in English and French, use the reader's words, and leave the detail to one "?" help each for the schedule, the goal, the time zone and Boost, and to the guides.

#### Scenario: Help
- **WHEN** the user presses "?" beside Boost with the UI in French
- **THEN** a window says that a Boost respects the current limit and load shedding, and ends at its time, or when the car is unplugged

## MODIFIED Requirements

### Requirement: The main action matches the situation
The main button SHALL offer "Switch back to Normal" in mode Off, "Pause" while Nova requests charging with a vehicle connected, "Resume" when paused by the user or externally, "Resume without limit" when the session limit is reached with no user pause and no external stop, whatever else is awaited, a countdown with "Stay paused" during an automatic resume, "Stay paused" while waiting for the sun or a slot, and SHALL be hidden when no action applies. It SHALL never be a clickable placeholder.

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
- **THEN** the screen says that the user paused the charge, and offers "Resume"

#### Scenario: Session limit reached
- **WHEN** the closed gates are only `session_limit` and a vehicle is connected
- **THEN** "Resume without limit" is offered and sends the resume command

#### Scenario: Session limit reached at night in mode Solar
- **WHEN** the session limit is reached in mode Solar and there is no sun either
- **THEN** "Resume without limit" is offered, not "Stay paused"

#### Scenario: Waiting for a slot
- **WHEN** the mode is Scheduled, a vehicle is connected and the closed gates are only `schedule`
- **THEN** "Stay paused" is offered without a countdown, with Boost beside it

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL offer the sections Schedule, Wi-Fi, Status, Installer, MQTT, Measurements, Load shedding, Solar and Developer, plus Home Assistant as a placeholder, and the History tab as a placeholder. A placeholder SHALL show only that it is planned, with no control and no sample data.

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

### Requirement: The Charging screen says what the sun allows
While the sun decides, in mode Solar or Scheduled, the banner SHALL say in plain words what decides the current when solar binds: following the surplus, holding 6 A with the time left, waiting for enough sun, or no recent meter value with its reason. When another cap or pause decides, the banner SHALL name that one. The details SHALL list the solar cap.

#### Scenario: Hold
- **WHEN** `solar.state` is `holding` with `hold_left_ms` 240000 and solar binds
- **THEN** the banner says that there is not enough sun, and that charging goes on at 6 A for 4:00 more, then pauses

#### Scenario: Waiting
- **WHEN** `solar.state` is `waiting` and `binding` is `solar`
- **THEN** the banner says that the car is not charging, that Nova starts by itself when there is enough sun, and that Boost charges now; it does not say "below minimum current"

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

#### Scenario: Outside the slots
- **WHEN** the mode is Scheduled, the goal is not reached, the sun decides and there is not enough of it
- **THEN** the banner says that charging starts with the sun or at the next slot, with its time

### Requirement: Saving MQTT or measurement settings warns in mode Solar
While the sun decides, in mode Solar or Scheduled, the MQTT section and the Measurements section SHALL each warn, before saving, that the solar charge drops to 6 A, then pauses after the hold time if no new meter value arrives. The warning of load shedding SHALL stay beside it while load shedding is on.

#### Scenario: Save in mode Solar
- **WHEN** the mode is Solar, load shedding is off and the installer opens the MQTT or the Measurements section
- **THEN** the solar warning is shown beside the save button, and the one of load shedding is not

#### Scenario: Save in a slot
- **WHEN** the mode is Scheduled with the sun option on, and the installer opens the MQTT section during a slot whose goal is not reached
- **THEN** the solar warning is not shown; it is once the goal is reached and the sun decides

### Requirement: Durations use one format
Every duration SHALL be shown as `m:ss` below one hour and `h:mm:ss` from one hour, in every screen and language, except the time of a session limit, its used part and its rest, the duration chosen for a limit or a Boost, and the time left of a Boost: they SHALL be shown in hours and minutes, as "45 min", "2 h" or "1 h 10".

#### Scenario: Long session
- **WHEN** `energy.session_charge_time_s` is 6120
- **THEN** the charging time reads `1:42:00`

#### Scenario: Time of a session limit
- **WHEN** a session limit of 7200 s has 4210 s counted
- **THEN** the screen shows "1 h 10 of 2 h" and "50 min left"

#### Scenario: Time left of a Boost
- **WHEN** a Boost has 5400 s left
- **THEN** the screen shows "1 h 30 left"

### Requirement: One control sets every value of a limit
The current, the duration and the energy of a limit, the goal of the schedule and the duration of a Boost SHALL be set with the same control: the value in large, − and + for one fine step (1 A, 5 min, 1 kWh), and a slider. The slider of a duration, 5 min (Boost: 15 min) to 24 h, SHALL have its positions closer together in time for short durations than for long ones; the one of an energy, 1 to 200 kWh, SHALL have one every 5 kWh. A value set elsewhere SHALL be shown as it is.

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

#### Scenario: Duration of a Boost
- **WHEN** the user chooses a Boost for a duration and moves the slider from one end to the other
- **THEN** it goes from 15 min to 24 h, and − is not offered at 15 min

### Requirement: Only charge commands stop while the controller cannot be reached
The charge commands are the mode, pause and resume, the permanent, temporary and session limits and their removal, Boost and its stop. While the controller link is not up or Nova is stalled, the UI SHALL disable only them and SHALL keep the installer actions available (login and PIN, installer limits and commissioning, Wi-Fi and system settings, access-point password, restart, factory reset, firmware update), each under its server-side guards.

#### Scenario: Installer actions during a link loss
- **WHEN** the state reports `link: down` and an installer is logged in
- **THEN** restart, firmware update, factory reset, Wi-Fi and system settings and the installer limits stay enabled, while mode, pause, resume, Boost and the limit controls are disabled

#### Scenario: Commissioning during a link loss
- **WHEN** an installer sets the installer maximum while the state reports `link: down` and the request answers 200
- **THEN** the UI says the value is saved and will be used when the controller answers again, and the Charge screen still shows no current figure
