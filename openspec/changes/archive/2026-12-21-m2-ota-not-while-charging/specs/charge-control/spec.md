## ADDED Requirements

### Requirement: A firmware update hold closes a gate
Nova SHALL take the firmware update hold as a level input, an upload number or none, read before every input call, command calls included. It SHALL keep the gate "firmware update" closed while a number is given. The state SHALL show the number in force and the time Nova first saw it.

#### Scenario: Hold during a connected vehicle
- **WHEN** a vehicle is connected in state 0x02 in mode Normal and the update hold is raised
- **THEN** `$FS` is the next control frame, and once the controller reports state 0xFE the status is "paused by Nova (gate)" with the closed gate "firmware update"

#### Scenario: Resume refused during the hold
- **WHEN** the update hold is in force and the user sends resume
- **THEN** the command is refused with reason "gate closed: firmware update" and nothing is sent

#### Scenario: Short press during the hold
- **WHEN** the update hold is in force, the button is owned, and `$AN 0` arrives
- **THEN** no control frame is sent and a "resume refused: firmware update" event is emitted

#### Scenario: Hold never raises the current
- **WHEN** random sequences of hold numbers, controller bytes, ticks and commands are applied
- **THEN** no `$FE` and no `$SB` that ends a pause is sent while a hold is in force within its bound, and the permitted current never rises because of the hold

### Requirement: The update hold is bounded in the charging core
The gate "firmware update" SHALL stay closed for at most 400000 ms after Nova first saw an upload number. A new number SHALL restart the bound.

#### Scenario: Hold that outlives its bound
- **WHEN** the same upload number is given for 400000 ms after Nova first saw it
- **THEN** the gate "firmware update" opens, a warning is logged once, and the pause ends by the resume rules

#### Scenario: New upload number
- **WHEN** a hold ends and a new upload number is given 1000 ms later
- **THEN** the gate is closed again for at most 400000 ms from the new number

### Requirement: Ending the update hold only reopens its gate
Ending the update hold SHALL only reopen the gate "firmware update". The pause then ends by the existing resume rules, and a user pause, an external stop or mode Off stays.

#### Scenario: Hold released
- **WHEN** Nova paused the controller for the update hold at t = 0 and the hold ends at t = 10000 ms with every other gate open
- **THEN** no `$FE` is sent before t = 40000 ms, and one `$FE` is sent after it if every gate stayed open

#### Scenario: External stop kept across the hold
- **WHEN** an external stop is latched before the hold and the hold ends
- **THEN** no `$FE` is sent and the status stays "paused externally"

### Requirement: A pause handed over by a firmware update is Nova's
When Nova starts with an update hand-over hint, a first state observation that is a reading received with the link up and shows the controller sleeping SHALL be Nova's own gate pause, not an external stop. That pause SHALL end only by the resume rules: after the minimum off time from Nova's start, and after every gate has stayed open for the resume dwell.

#### Scenario: Sleeping controller after an update hand-over
- **WHEN** Nova starts with the hint in mode Normal and the resync finds the controller in state 0xFE with a vehicle connected
- **THEN** the status is "paused by Nova", no `$FE` is sent before 30000 ms after Nova's start or before the dwell, then one `$FE` is sent

#### Scenario: Sleeping controller without a hand-over
- **WHEN** Nova starts without the hint and the resync finds the controller in state 0xFE
- **THEN** the status is "paused externally" and no `$FE` is sent

#### Scenario: Hand-over with mode Off restored
- **WHEN** Nova starts with the hint and mode Off, and the resync finds the controller in state 0xFE
- **THEN** no `$FE` is sent while the mode is Off

### Requirement: The hand-over hint is used once
The hand-over hint SHALL be discarded by a first state observation that does not show the controller sleeping, by a first sleeping report received while the link is down, by a controller reboot seen or detected before the first observation, and when no state observation has come within 15000 ms of the charging core's creation.

#### Scenario: Controller awake at the first reading
- **WHEN** Nova starts with the hint and the first reading shows state 0x01, and the controller later sleeps on its own
- **THEN** that sleep is an external stop

#### Scenario: Controller reboot before the first reading
- **WHEN** Nova starts with the hint and the link detects a controller reboot before the first state reading, which then shows state 0xFE
- **THEN** that sleep is an external stop

#### Scenario: First sleeping report while the link is down
- **WHEN** Nova starts with the hint and, before the resync, the controller reports state 0xFE unsolicited while the link is down
- **THEN** that sleep is an external stop, the hint is discarded, and no `$FE` is sent

#### Scenario: Hand-over hint expires
- **WHEN** Nova starts with the hint, the link stays down for 20000 ms, and the first reading then shows state 0xFE
- **THEN** that sleep is an external stop and no `$FE` is sent
