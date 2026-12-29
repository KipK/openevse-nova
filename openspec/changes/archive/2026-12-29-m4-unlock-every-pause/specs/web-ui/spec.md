## MODIFIED Requirements

### Requirement: The main action matches the situation
The main button SHALL offer "Switch back to Normal" in Off, "Pause" while Nova requests charging with a vehicle connected, "Start without badge" while one awaits a badge with remote start on, "Resume" during a user pause, "Resume without limit" when the session limit is reached without such a pause, whatever else is awaited, a countdown with "Stay paused" during an automatic resume, "Stay paused" while waiting for sun or a slot, else nothing, never a clickable placeholder.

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
- **THEN** the banner says that the charge is paused until a resume, and offers Resume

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

## ADDED Requirements

### Requirement: The page does not name an author it cannot know
A user pause SHALL be shown with a neutral text that says that the charge is paused and that Resume starts it: after a restart, nobody may have asked for it.

#### Scenario: Nova restarted during a pause
- **WHEN** the user paused, Nova restarts, and the page is opened again
- **THEN** the page says that the charge is paused and offers Resume, and names neither the user nor the controller
