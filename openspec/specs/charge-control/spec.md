# charge-control Specification

## Purpose

Defines how Nova turns controller observations, user commands and the constraint resolver into the run/pause and current it asks the controller for, which state it reports, and which events it emits for the API and for settings persistence.

## Requirements

### Requirement: Charge status comes from fresh observations
Nova SHALL report a charge status (unknown, disconnected, connected, charging, paused by Nova with its cause: mode Off, user pause, gate, minimum off time or resuming; disabled; fault) from the latest controller observations. It SHALL be unknown before the first completed resync, while the link is down, or when the state reading is too old, and paused in state 0xFF from `vehicle-wake`. Each measured value SHALL carry its observation time and a stale flag.

#### Scenario: Nova restart while charging
- **WHEN** Nova starts while the controller charges in state 0x03
- **THEN** the status is "unknown" until the resync completes, then "charging", and no `$FS` is sent

#### Scenario: Link down hides the status
- **WHEN** the link goes down at t = 100000 ms while charging at 15800 mA measured
- **THEN** the status is "unknown" and the measured current is reported as 15800 mA observed at most at t = 100000 ms, marked stale

#### Scenario: Requested, effective and measured current
- **WHEN** the user limit is 16000 mA, the cable cap 20000 mA, the installer maximum 32000 mA, and `$GG` reports 15800 mA
- **THEN** the state reports user limit 16000 mA, permitted current 16000 mA with binding source "user", requested run at 16 A, and measured current 15800 mA

#### Scenario: Disabled controller
- **WHEN** the controller reports state 0xFF, not from a `$FD` of `vehicle-wake`
- **THEN** the status is "disabled" and neither `$FS` nor `$FE` is sent

#### Scenario: Disabled by Nova before a restart
- **WHEN** the controller reports state 0xFF after the `$FD` of a try of `vehicle-wake`
- **THEN** the status is "paused by Nova (resuming)"

### Requirement: Target follows every input
Nova SHALL recompute the controller target from the resolver after every controller input, command and clock tick, and at least once per 1000 ms without input, tagged with the current sync generation. The link SHALL act only on the target computed from its latest snapshot.

#### Scenario: Target refreshed without input
- **WHEN** the link is synced, charging at 16 A, and no byte or command arrives for 30000 ms
- **THEN** a target of the current generation is set at least once per 1000 ms and heartbeat pulses continue

#### Scenario: Fault clears without a pause
- **WHEN** the controller reported GFCI fault state 0x06, the target was pause, and an `$AT` reports state 0x03 with the fault gone
- **THEN** the next control frame is not `$FS`, and the target is run at the permitted current

### Requirement: Never above the permitted current
Every run target SHALL be the resolver's controller target for the latest inputs or, during the short charge of `vehicle-wake`, the lower of it and 8 A. Nova SHALL NOT ask the controller for a current above the permitted current, including across resyncs, controller reboots and commands. The one exception is `$SC 6 V`, the lowest value, when a pause follows or is in force.

#### Scenario: Cable cap below the user limit
- **WHEN** the user limit is 32000 mA and the cable cap 20000 mA
- **THEN** every `$SC n V` sent has n ≤ 20

#### Scenario: Load shedding cap falls in the turn of a controller reboot
- **WHEN** Nova charges at 32 A, and the load shedding cap falls to 20 A in the turn that learns of a controller reboot
- **THEN** no `$SC n V` sent from that turn on has n > 20 while the cap lasts

### Requirement: Commands are validated synchronously
Each command SHALL be accepted or refused in the call that submits it. A refused command SHALL change nothing and SHALL give a reason. An accepted command SHALL take effect in the same call. Settings commands (mode, limits) SHALL be idempotent: repeating one SHALL change nothing more and emit no further event.

#### Scenario: Limit below the J1772 minimum
- **WHEN** the user sets a permanent limit of 5000 mA with an installer maximum of 32000 mA
- **THEN** the command is refused with reason "out of range 6000 to 32000 mA" and the limit is unchanged

#### Scenario: Limit above the installer maximum
- **WHEN** the user sets a permanent limit of 40000 mA with an installer maximum of 32000 mA
- **THEN** the command is refused with reason "out of range 6000 to 32000 mA"

#### Scenario: Repeated mode command
- **WHEN** mode Off is set twice in a row
- **THEN** both are accepted and exactly one settings event is emitted

### Requirement: Mode Off pauses within one loop period
In mode Off the target SHALL be pause from the call that accepts the command. While the link is synced and no fault is reported, `$FS` SHALL be the next control frame, sent within the reply timeout of 2000 ms; during a fault it SHALL follow the end of the fault. A controller that becomes active while the mode is Off SHALL be paused again.

#### Scenario: Off during charge
- **WHEN** the controller charges at 16 A, a `$GG` poll is in flight, and mode Off is accepted at t = 100000 ms
- **THEN** `$FS` is the next control frame, sent by t = 102000 ms, and no `$FE` is sent while the mode is Off

#### Scenario: Off during a controller fault
- **WHEN** the controller is in GFCI fault state 0x06 and mode Off is accepted
- **THEN** no `$FS` is sent during the fault, and `$FS` is the next control frame once a state without fault is observed

#### Scenario: Off while the link is down
- **WHEN** mode Off is accepted while the link is down
- **THEN** the command is accepted, the status stays "unknown", and after the next resync `$FS` is sent with no `$FE` before it

#### Scenario: Local resume while Off
- **WHEN** the mode is Off, the controller sleeps, and a local button press makes it report state 0x03
- **THEN** `$FS` is sent again within 1000 ms

### Requirement: Nova owns the controller button
After each resync, when the controller settings show its button enabled, Nova SHALL request once the read-verified `$FF B 0`, so presses arrive as `$AN`. In any mode but Off a short press SHALL pause in states 0x02/0x03 and act as a resume in any paused or held state (exception: "A resume that waits for the sun can be undone"); otherwise (state 0x01, a fault, 0x00 not held), in mode Off, and for a long press it SHALL only be reported.

#### Scenario: Button disabled at sync
- **WHEN** a resync completes and `$GE` shows flag 0x8000 clear
- **THEN** `$FF B 0` is sent once, then verified with `$GE`, and no `$FF` is sent when the flag is already set

#### Scenario: Short press while charging
- **WHEN** the controller charges in mode Normal and `$AN 0` arrives
- **THEN** `$FS` is the next control frame and the status is "paused by Nova (user pause)"

#### Scenario: Short press while paused by the button
- **WHEN** the controller was paused by a short press more than 30000 ms ago and `$AN 0` arrives with every gate open
- **THEN** `$FE` is sent without waiting for the dwell

#### Scenario: Short press with a closed gate
- **WHEN** Nova holds the controller because the heartbeat is unavailable and `$AN 0` arrives
- **THEN** no control frame is sent and a "resume refused: heartbeat unavailable" event is emitted

#### Scenario: Short press while held after a reboot
- **WHEN** a user pause is latched, the controller rebooted into state 0x00 with the boot lock, and `$AN 0` arrives with every gate open
- **THEN** `$SB` is sent

#### Scenario: Short press while unplugged
- **WHEN** the controller is in state 0x01 and `$AN 0` arrives
- **THEN** no control frame is sent and the press is reported

#### Scenario: Short press in mode Off
- **WHEN** the mode is Off and `$AN 0` arrives
- **THEN** no control frame is sent and a "button ignored: mode Off" event is emitted

#### Scenario: Long press
- **WHEN** `$AN 1` arrives
- **THEN** a "long press" event is emitted and no control frame is sent

#### Scenario: Button cannot be disabled
- **WHEN** `$FF B 0` is answered `$OK`, `$GE` still shows the button enabled after the last attempt, and a local press later makes the controller report state 0xFE
- **THEN** a "controller button not under Nova control" warning was emitted and the status is "paused by Nova (user pause)"

#### Scenario: Local resume ends a user pause
- **WHEN** the controller keeps its button, the user paused with a pause command whose `$FS` was accepted in this controller boot, Nova read state 0xFE after that command, and a local press makes the controller report state 0x03
- **THEN** the user pause ends and no `$FS` is sent again

#### Scenario: Controller wake does not end a user pause
- **WHEN** the button is owned, the user paused with a pause command, and the controller reports state 0x03 on its own (delay timer)
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

#### Scenario: Short press during a fault
- **WHEN** the controller is in fault state 0x06 and `$AN 0` arrives
- **THEN** no control frame is sent and the press is reported

### Requirement: Nova resumes only what it paused or the user resumes
Nova SHALL end a pause (by `$FE`, or by an `$SB` that ends the pause) only in a mode other than Off with every gate open and no user pause, and either after an accepted resume, badge start, Boost or mode change from Off, or when Nova paused it itself and every gate has stayed open for the resume dwell (default 30000 ms) since they last reopened. Pausing SHALL never wait.

#### Scenario: Resume after Off
- **WHEN** Nova paused the controller for mode Off more than 30000 ms ago and the user sets mode Normal with every gate open
- **THEN** `$FE` is sent without waiting for the dwell

#### Scenario: Automatic resume waits for the dwell
- **WHEN** Nova paused the controller at t = 0 because the fault reading went stale, and the reading is fresh and clear again at t = 5000 ms
- **THEN** no `$FE` is sent before t = 35000 ms, and `$FE` is sent after it if every gate stayed open

#### Scenario: Flapping gate
- **WHEN** the fault reading goes stale then fresh 5 times within 50000 ms
- **THEN** at most one `$FS` and no `$FE` are sent in that window

#### Scenario: Controller reboot during the dwell
- **WHEN** Nova paused the controller, the dwell is running, and the controller reboots with the boot lock enabled (state 0x00)
- **THEN** `$SB` is not sent before the dwell has passed

### Requirement: Pause ownership survives a link cut
A link cut alone SHALL NOT change who paused the controller. Each resume decision SHALL send at most one `$FE` that gets a final answer; a controller still sleeping after it is then held as a user pause, which only a new resume decision ends (a resume command, a short press, a Boost, or a mode change from Off).

#### Scenario: Nova pause survives a link flap
- **WHEN** Nova paused the controller for mode Off, the link goes down and resyncs, and the user sets mode Normal after the minimum off time
- **THEN** the status after the resync is "paused by Nova (mode Off)", and `$FE` is sent when mode Normal is accepted

#### Scenario: One resume per decision
- **WHEN** Nova resumes its own pause after the dwell and the controller answers `$FE` with `$OK` (or `$NK`) but stays in state 0xFE
- **THEN** exactly one `$FE` is sent, the status becomes "paused by Nova (user pause)", and a later resume command sends one more `$FE`

### Requirement: Minimum off time before a resume
Nova SHALL NOT send `$FE`, nor release the boot lock while a pause is held, within 30000 ms of the start of the off time, whatever the path (command, button, badge, Boost, mode change, slot start, automatic resume). A resume command inside that time SHALL be refused with the remaining seconds; a mode change from Off, a badge start, a manual start and a Boost SHALL be accepted and their resume deferred. Pausing SHALL never wait.

#### Scenario: Resume right after a pause
- **WHEN** the user sends pause at t = 0 and resume at t = 10000 ms with every gate open
- **THEN** the resume is refused with reason "too soon" and retry_after_s 20, and no `$FE` is sent

#### Scenario: Normal right after Off
- **WHEN** mode Off is set at t = 0 during a charge and mode Normal at t = 10000 ms with every gate open
- **THEN** mode Normal is accepted, the state shows a resume time of t = 30000 ms, and `$FE` is not sent before it

#### Scenario: Button resume too soon
- **WHEN** a short press paused the charge at t = 0 and another short press arrives at t = 5000 ms
- **THEN** no `$FE` is sent and a "resume refused: too soon" button event is emitted

#### Scenario: Pause-resume flood
- **WHEN** a client alternates pause and resume every 100 ms for 600000 ms
- **THEN** at most 20 `$FE` frames are sent

#### Scenario: Manual start inside the off time
- **WHEN** a car waits by `manual-start` and a resume arrives at t = 10000 ms of the off time
- **THEN** it is accepted, the state shows a resume time of t = 30000 ms, and `$FE` is not sent before it

### Requirement: The off time starts when the relay may open
The off time SHALL start at Nova's start; at a `$FS` sent while the controller was last known in state 0x01 to 0x03 (the re-send after `$AB` included); at an observed 0x02/0x03 → 0xFE transition; at a 0xFE reading that shows the relay closed; and at a controller reboot from state 0x02 or 0x03. Other `$FS` (to state 0x00 or sleeping) SHALL NOT restart it, except while a wake is watched. Inside the off time Nova SHALL NOT release the boot lock, even with no pause latched yet.

#### Scenario: Resyncs do not extend the minimum off time
- **WHEN** Nova paused a charge with `$FS` at t = 0 for mode Off, and the controller reboots or the link resyncs at t = 10000 ms and t = 20000 ms, each followed by a `$FS` to the rebooted or sleeping controller
- **THEN** a resume at t = 30000 ms is not deferred or refused as too soon

#### Scenario: Pause re-sent after a lost boot report
- **WHEN** the controller was last known charging, mode Off is accepted, and the controller reboots before `$FS` is sent, its `$AT 00` boot report lost and its `$AB` received
- **THEN** the `$FS` re-sent after `$AB` starts the minimum off time, and a resume 10000 ms later is refused as too soon

#### Scenario: Controller reboot mid-charge
- **WHEN** the controller charges at 16 A in mode Normal with no pause held and reboots at t = 0 (`$AT 00`, `$AB`) with the boot lock enabled
- **THEN** `$SC 16 V` is sent at once, the status is "paused by Nova (minimum off time)" with a resume time of t = 30000 ms, a short press before it is refused as too soon, and `$SB` is sent at t = 30000 ms, not before

#### Scenario: Reboot right after a resume
- **WHEN** Nova's `$FE` is answered `$OK`, or its `$SB` releases the boot lock, and the controller reboots before any state reading shows it active
- **THEN** the minimum off time starts at the reboot

#### Scenario: Pause from state A
- **WHEN** the controller was last known in state 0x01 and Nova sends `$FS` for mode Off at t = 0
- **THEN** a resume at t = 10000 ms is refused as too soon

#### Scenario: Controller reboot inside the minimum off time keeps the lock
- **WHEN** Nova sends `$FS` at t = 0 for a closed gate, the gate reopens, and the controller reboots into state 0x00 with the boot lock before reporting state 0xFE
- **THEN** `$SB` is not sent before t = 30000 ms

### Requirement: User limit, permanent or temporary
The user SHALL set a permanent limit, or a temporary limit for 60 to 86400 s, each between 6000 mA and the installer maximum, and SHALL be able to clear the temporary limit. A decrease SHALL be the next control command sent. An increase SHALL pass through every cap.

#### Scenario: User lowers the limit during charge
- **WHEN** the controller charges at 32 A and the user sets a permanent limit of 10000 mA at t = 50000 ms
- **THEN** `$SC 10 V` is the next control frame, sent by t = 52000 ms

#### Scenario: Raise passes through the caps
- **WHEN** the cable cap is 20000 mA, the user limit 10000 mA, and the user sets a permanent limit of 32000 mA
- **THEN** `$SC 20 V` is sent and the binding source is "cable"

#### Scenario: Temporary limit ends
- **WHEN** the permanent limit is 32000 mA and a temporary limit of 10000 mA for 7200 s is set at t = 0
- **THEN** the target is 10 A until t = 7200000 ms, then 32 A, and the settings change without temporary limit is reported

#### Scenario: Clear the temporary limit
- **WHEN** a temporary limit of 10000 mA is active over a permanent limit of 16000 mA and the user clears it
- **THEN** the target becomes 16 A and the settings change without temporary limit is reported

### Requirement: User settings boundary
Nova SHALL start from given user settings (mode, permanent limit, temporary limit, session limit) and SHALL expose them in the state with a revision number incremented on every change, including the end of a temporary or session limit and a session limit reached, so they can be persisted from the state without relying on events. A restored current limit outside 6000 mA to the installer maximum SHALL be clamped into that range with a warning.

#### Scenario: Restored mode Off
- **WHEN** Nova starts with mode Off while the controller charges
- **THEN** `$FS` is the first control frame after the resync and no `$FE` is sent

#### Scenario: Restored limit above the installer maximum
- **WHEN** Nova starts with a permanent limit of 40000 mA and an installer maximum of 32000 mA
- **THEN** the permanent limit is 32000 mA, the settings revision is incremented, and a "settings clamped" warning is emitted

#### Scenario: Settings change survives event overflow
- **WHEN** the user lowers the permanent limit to 10000 mA and 40 more events are emitted before any is drained
- **THEN** the state shows the permanent limit 10000 mA with a settings revision one higher than before

#### Scenario: Counting is not a settings change
- **WHEN** a session limit counts from 0 to 5000 Wh without being reached
- **THEN** the settings revision does not change

### Requirement: Event stream with sequence numbers
Each event SHALL carry a sequence number one greater than the previous event, and the state SHALL carry the sequence number of the last event. The event queue SHALL be bounded; on overflow the oldest events SHALL be dropped and counted, so a consumer sees a gap in the sequence numbers.

#### Scenario: Consumer reads state then events
- **WHEN** a consumer reads the state with sequence number 41 and then drains events
- **THEN** the first event it receives has sequence number 42

#### Scenario: Event overflow leaves a gap
- **WHEN** 40 events are emitted without draining and the queue holds 32
- **THEN** the first drained event has a sequence number 8 higher than the first emitted, and the dropped counter is 8

#### Scenario: Controller reboot is reported
- **WHEN** the link reports a controller reboot
- **THEN** a "controller rebooted" event is emitted with the next sequence number

### Requirement: Control invariants
For any sequence of controller bytes, ticks, commands and clock settings, Nova SHALL NOT panic and SHALL use bounded memory. It SHALL NOT send `$SC n V` with n × 1000 above the latest permitted current, and SHALL NOT send `$FE`, nor an `$SB` that ends a pause (Nova pause or user pause held), while the mode is Off, or without a resume decision. Releasing the boot lock with no pause held is not a resume.

#### Scenario: Arbitrary control sequences
- **WHEN** random byte streams, ticks, commands, wall-clock settings and controller behaviours are applied
- **THEN** every invariant holds against the fake controller's own record of who stopped it, and no evaluation panics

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

### Requirement: A pause handed over by the previous run is Nova's
When Nova starts with a hand-over hint, whether after an update, a planned restart, a panic or a watchdog reset, a first state observation received with the link up that shows the controller sleeping and its boot lock released SHALL be Nova's own gate pause; with the lock shown or unknown it SHALL be a user pause. The handed over pause SHALL end only by the resume rules: after the minimum off time from Nova's start and the resume dwell with every gate open.

#### Scenario: Sleeping controller after an update hand-over
- **WHEN** Nova starts with the hint in mode Normal and the resync finds the controller in state 0xFE with a vehicle connected
- **THEN** the status is "paused by Nova", no `$FE` is sent before 30000 ms after Nova's start or before the dwell, then one `$FE` is sent

#### Scenario: Sleeping controller without a hand-over
- **WHEN** Nova starts without the hint and the resync finds the controller in state 0xFE
- **THEN** the status is "paused by Nova (user pause)" and no `$FE` is sent

#### Scenario: Hand-over with mode Off restored
- **WHEN** Nova starts with the hint and mode Off, and the resync finds the controller in state 0xFE
- **THEN** no `$FE` is sent while the mode is Off

#### Scenario: Restart during a load shedding stop
- **WHEN** Nova restarts with the hint during a load shedding stop, and two live readings of each needed input then allow 16000 mA
- **THEN** the status is "paused by Nova" from the first reading on, and one `$FE` is sent once every gate has stayed open for the resume dwell, without a user resume

#### Scenario: User pause before the first reading
- **WHEN** Nova starts with the hint, a pause command is accepted before the first state reading, and that reading shows state 0xFE
- **THEN** no `$FE` is sent until a resume

#### Scenario: Controller rebooted while Nova was down
- **WHEN** Nova starts with the hint, and the controller rebooted in the meantime into the sleep of its delay timer, so that the first reading shows state 0xFE with the boot lock (vflag 0x4000)
- **THEN** the status is "paused by Nova (user pause)", and no `$FE` is sent until a resume

### Requirement: The hand-over hint is used once
The hand-over hint SHALL be discarded by a first state observation that does not show the controller sleeping, by a first sleeping report received while the link is down, by a controller reboot seen or detected before the first observation, and when no state observation has come within 15000 ms of the charging core's creation.

#### Scenario: Controller awake at the first reading
- **WHEN** Nova starts with the hint and the first reading shows state 0x01, and the controller later sleeps on its own
- **THEN** that sleep is a user pause

#### Scenario: Controller reboot before the first reading
- **WHEN** Nova starts with the hint and the link detects a controller reboot before the first state reading, which then shows state 0xFE
- **THEN** that sleep is a user pause

#### Scenario: First sleeping report while the link is down
- **WHEN** Nova starts with the hint and, before the resync, the controller reports state 0xFE unsolicited while the link is down
- **THEN** that sleep is a user pause, the hint is discarded, and no `$FE` is sent

#### Scenario: Hand-over hint expires
- **WHEN** Nova starts with the hint, the link stays down for 20000 ms, and the first reading then shows state 0xFE
- **THEN** that sleep is a user pause and no `$FE` is sent

### Requirement: The offer ends with its cause
The offer of a pause for a hand-over SHALL end in the same step as the input that ends one of its conditions, and before a `$FE` of Nova's is written.

#### Scenario: User pause during a gate pause
- **WHEN** the pause is offered during a load shedding stop and a pause command is applied
- **THEN** the offer has ended when the command returns

#### Scenario: Nova resumes
- **WHEN** the pause is offered, every gate has stayed open for the dwell, and Nova takes its `$FE`
- **THEN** the offer has ended before that `$FE` is written

### Requirement: A wake counts as charging until its outcome is seen
A wake SHALL be watched from an accepted or unanswered `$FE` or `$SB`, a fault reading, or a 0x00 reading right after 0xFE or after the 0xFF of a try of `vehicle-wake`, until a reading of 0x01 to 0x03 or 0xFE, or a controller reboot: the relay closes up to 250 ms after a 0x00 reading, and its report can be lost. A `$FS`, a 0x00 reading, or a reading taken while a `$FE` is pending SHALL NOT end the watch.

#### Scenario: Only an outcome ends the watch on a wake
- **WHEN** Nova's `$FE` is answered `$OK`, several readings show state 0x00, the `$AT 03` is lost, and Nova then sends `$FS` for a closed gate
- **THEN** that `$FS` starts the off time, and after a reading of state 0x01 to 0x03 only the ordinary rules start it

#### Scenario: Readings before the wake reply
- **WHEN** a 0xFE reading arrives while Nova's `$FE` is pending, the `$FE` is then answered `$OK`, the next reading is 0x00, the `$AT 03` is lost, and Nova sends `$FS` for a closed gate
- **THEN** that `$FS` starts the off time

#### Scenario: Sleep after a wake and a lost pause
- **WHEN** the controller sleeps, Nova's `$FE` wakes it with no reading of it, Nova's `$FS` for a closed gate is lost, and the controller then sleeps by itself
- **THEN** neither `$FE` nor `$SB` is sent within 30000 ms after that 0xFE reading

#### Scenario: Pause after a fault whose end was not seen
- **WHEN** the controller goes from 0x03 to a fault, the next reading is 0x00, the relay closes again with its `$AT 03` lost, and Nova sends `$FS` for a closed gate
- **THEN** neither `$FE` nor `$SB` is sent within 30000 ms after that `$FS`

#### Scenario: Relay opened with a fault as the last reading
- **WHEN** the last reading is a fault, the relay closes again with no reading of it, and the controller then sleeps by itself
- **THEN** a resume command within 30000 ms after that 0xFE reading is refused as too soon

#### Scenario: Pause after a local wake whose relay closure was not seen
- **WHEN** the button or the delay timer wakes a sleeping controller, the next reading is 0x00, the `$AT 03` is lost, and Nova sends `$FS` for a closed gate
- **THEN** neither `$FE` nor `$SB` is sent within 30000 ms after that `$FS`

#### Scenario: Local wake during a switch-off
- **WHEN** a button that the controller owns wakes it from the 0xFF of a try, the next reading is 0x00, the `$AT 03` is lost, and Nova sends `$FS` for a closed gate
- **THEN** neither `$FE` nor `$SB` is sent within 30000 ms after that `$FS`

### Requirement: A watched wake starts the off time
While a wake is watched, a `$FS` or a change to state 0xFE SHALL start the off time. After a `$FE`, a 0xFE reading SHALL start it even with no change of state, once per `$FE`. Repeated 0x00 readings SHALL NOT restart it.

#### Scenario: Pause after a wake whose relay closure was not seen
- **WHEN** Nova's `$FE` is answered `$OK` at t = 60000 ms, the next reading is 0x00, the `$AT 03` of the relay closure is lost, and Nova sends `$FS` for a closed gate at t = 64900 ms, before the next `$GS`
- **THEN** neither `$FE` nor `$SB` is sent before t = 94900 ms

#### Scenario: Sleep after a wake whose relay closure was not seen
- **WHEN** Nova's `$FE` is answered `$OK` at t = 60000 ms, the reading at t = 60100 ms is 0x00, the `$AT 03` is lost, and the next reading at t = 64900 ms shows state 0xFE
- **THEN** a resume command at t = 92000 ms is refused as too soon

#### Scenario: Asleep before and after a wake
- **WHEN** the controller sleeps, Nova's `$FE` is accepted or gets no answer, every report of the relay closing and opening is lost, and the next reading at t = 64900 ms shows state 0xFE again
- **THEN** neither `$FE` nor `$SB` is sent before t = 94900 ms

#### Scenario: Controller that stays in state 0x00 after the boot lock release
- **WHEN** Nova's `$SB` is answered and every later reading shows state 0x00, with every gate open
- **THEN** those readings start the off time at most once for that `$SB`, so the controller is not held for ever

### Requirement: A sleep that shows the relay closed starts the off time
A 0xFE reading whose vflags show the relay closed (0x0040) SHALL start the off time, whatever was read before it: a charge has just stopped. The next such readings in a row SHALL move the start only within 3000 ms of the first one, so that a flag that stays set does not hold the controller for ever. Another reading, a link cut or a controller reboot ends the row.

#### Scenario: Pause after a wake of which nothing was read
- **WHEN** the last reading is 0xFE, the button or the delay timer wakes the controller, no report of it is read, and Nova sends `$FS` for a closed gate or a user pause while the relay is closed
- **THEN** neither `$FE` nor `$SB` is sent within 30000 ms after that `$FS`, and a resume command before that is refused as too soon

#### Scenario: Sleep after a wake of which nothing was read
- **WHEN** the last reading is 0xFE, a local wake closes the relay with no report read, and the controller then sleeps by itself, its `$AT` showing 0xFE and the relay closed
- **THEN** a resume command within 30000 ms after that reading is refused as too soon

#### Scenario: Sleep with the relay closed after a link cut
- **WHEN** Nova pauses a charge and reads 0xFE with the relay closed, the link then drops, a local wake closes the relay again during the cut, the controller sleeps by itself, and the first reading after the cut shows 0xFE with the relay closed
- **THEN** a resume command within 30000 ms after that reading is refused as too soon

#### Scenario: Relay flag that stays set
- **WHEN** Nova pauses a charge at t = 0, and every later reading shows 0xFE with the relay closed, with no link cut
- **THEN** a resume command at t = 29000 ms is refused as too soon, and one at t = 34000 ms is accepted

### Requirement: A user pause outlives an older wake
While the controller is known to keep its button, a local press that wakes the controller SHALL end a user pause only if Nova read state 0xFE after it accepted the latest pause command. Otherwise the pause SHALL stay and Nova SHALL pause the controller again.

#### Scenario: Pause after a press whose report was lost
- **WHEN** the controller keeps its button, the controller sleeps, a local press wakes it and its `$AT 03` is lost, and the user sends pause before the next state reading, which shows 0x03
- **THEN** the user pause stays, `$FS` is sent once after that reading, and no `$FE` is sent

#### Scenario: Pause while a press wakes the controller
- **WHEN** the controller keeps its button, the controller sleeps, and the user sends pause 100 ms after a local press, while the controller is in state 0x00 and before it reports state 0x03
- **THEN** the user pause stays, `$FS` is sent once after that report, and no `$FE` is sent

#### Scenario: Press before the pause was read back
- **WHEN** the controller keeps its button, the controller sleeps, the user sends pause, and a local press wakes the controller before Nova reads state 0xFE again
- **THEN** the user pause stays and `$FS` is sent once; a press made after Nova read state 0xFE ends the pause

### Requirement: Mode Solar needs the solar option
A change to mode Solar SHALL be refused, with nothing changed, while the solar option is off. A change to another mode SHALL never depend on it. Turning the option off SHALL be refused while the mode is Solar, because Nova never changes the mode by itself.

#### Scenario: Option off
- **WHEN** the solar option is off and a client asks for mode Solar
- **THEN** the command is refused with reason "solar option off" and the mode is unchanged

#### Scenario: Option turned off in mode Solar
- **WHEN** the mode is Solar and the installer turns the solar option off
- **THEN** it is refused, nothing is stored, and charging follows the surplus as before

#### Scenario: Both at once
- **WHEN** a change to mode Solar is accepted while the option is being turned off, so that Nova ends in mode Solar with the option off
- **THEN** the solar cap is 0 mA with the reason "option off", and modes Normal and Off are accepted

### Requirement: A resume in mode Solar waits for the sun
While the solar cap alone closes the gate (only "below minimum current" is closed, every other cap is at least 6000 mA, and the solar option is on), Nova SHALL accept a resume command, a short press and a change from Off to Solar as with every gate open. An accepted one, and one overtaken by a cloud before its `$FE`, SHALL end the user pause and become a pause by Nova for this gate, resumed by itself when there is enough sun. Only the schedule gate SHALL be treated so too.

#### Scenario: Resume at night in mode Solar
- **WHEN** the user paused at 17:00 in mode Solar and sends resume at 21:00 with no surplus
- **THEN** the command is accepted, no `$FE` is sent in the night, and the status is a pause by Nova for lack of sun

#### Scenario: Short press at night in mode Solar
- **WHEN** a short press paused the charge and another arrives an hour later with no surplus
- **THEN** the pause of the user ends, no `$FE` is sent, and the charge starts when the surplus is steady

#### Scenario: Cloud before the resume is sent
- **WHEN** a resume that ends a user pause is accepted with enough sun, and the surplus is lost before `$FE` is sent, with `$SC` still pending
- **THEN** no `$FE` is sent, the user pause does not come back, and exactly one `$FE` is sent when the surplus is steady again

#### Scenario: Load shedding too
- **WHEN** the solar cap is 0 mA, the load shedding cap 4000 mA, and the user sends resume
- **THEN** the command is refused and the pause of the user stays

#### Scenario: Another gate closes before the sun
- **WHEN** a resume was accepted at night and the heartbeat is lost for 60 s before the morning
- **THEN** charging still starts by itself in the morning, by the rules of a pause by Nova

#### Scenario: Stop after the resume
- **WHEN** a resume was accepted at night, and the controller is then read awake at a button that Nova does not own, and asleep again before any new `$FS` of Nova
- **THEN** the status is "paused by Nova (user pause)" and the sun does not resume it

#### Scenario: Another gate closes after `$FE`
- **WHEN** a resume of a user pause is accepted in mode Solar, `$FE` is sent and not answered, and the heartbeat gate closes
- **THEN** the pause is Nova's, and the charge starts by the usual resume rules

#### Scenario: Option off
- **WHEN** Nova is in mode Solar with the option off and the user sends resume
- **THEN** the command is refused with the closed gate, and no pause ends

#### Scenario: Pause after the resume
- **WHEN** a resume was accepted at night and the user then sends pause
- **THEN** the morning sun starts nothing

#### Scenario: Nova restarts while waiting
- **WHEN** a resume was accepted at night and Nova restarts before the morning, with no confirmed `$FS` of its own to hand over
- **THEN** the status is "paused by Nova (user pause)" and nothing starts without a new resume

### Requirement: A temporary limit ends at a wall-clock time
A temporary limit SHALL end at an absolute wall-clock time and SHALL be refused while the wall clock is not set. When restored after a restart, a temporary limit above the permanent limit (a "raising temporary limit") SHALL be dropped (a wrong wall clock could otherwise extend it); a lower one SHALL apply as the lower of the permanent and temporary limits until a plausible wall clock (not earlier than the time the limit was set) is known, then until its end time. It SHALL never be extended.

#### Scenario: Temporary limit without a clock
- **WHEN** the wall clock is not set and the user sets a temporary limit of 10000 mA for 3600 s
- **THEN** the command is refused with reason "clock not set"

#### Scenario: Restored before the clock is set
- **WHEN** Nova restarts with a permanent limit of 32000 mA and a temporary limit of 10000 mA ending at 1798761600 s, and no wall clock yet
- **THEN** the user limit is 10000 mA

#### Scenario: Raising temporary limit not restored after a restart
- **WHEN** Nova restarts with a permanent limit of 16000 mA and a temporary limit of 32000 mA that has not ended, and the wall clock is then set
- **THEN** the user limit stays 16000 mA, the temporary limit is dropped, and the settings revision is incremented

#### Scenario: Clock set after the end time
- **WHEN** a restored temporary limit ends at 1798761600 s and the wall clock is then set to 1798765200 s
- **THEN** the permanent limit applies and the settings change without temporary limit is reported

#### Scenario: Clock earlier than the set time
- **WHEN** a restored temporary limit of 10000 mA was set at 1798758000 s, the permanent limit is 32000 mA, and the wall clock is set to 1767225600 s
- **THEN** the user limit stays 10000 mA and the temporary limit is kept

### Requirement: A controller without a front button is recognised
Nova SHALL take the front button as absent only when, in the current sync generation, a controller of generation 8 or later answered `$FF B 0` twice with a `$NK` carrying the matching sequence id, and never with `$OK`. Anything else, silence and an unknown version included, SHALL NOT make it absent. An absent button SHALL be reported as not owned and SHALL NOT give the "controller button not under Nova control" warning.

#### Scenario: Wi-Fi build of 9.x
- **WHEN** a controller `9.0.0.legacy` answers `$FF B 0` twice with `$NK` and the matching sequence id
- **THEN** the button is absent, `button_owned` is false and no warning is emitted

#### Scenario: Reply lost
- **WHEN** none of the attempts of `$FF B 0` gets an answer and `$GE` still shows the button enabled
- **THEN** the button is not absent, and the rules for a button that Nova does not own apply, except that a wake ends no user pause

#### Scenario: Button that stays with the controller
- **WHEN** `$FF B 0` is answered `$OK` three times and `$GE` still shows the button enabled
- **THEN** the button is not absent and the warning is emitted

#### Scenario: One false refusal
- **WHEN** a controller whose button stays its own refuses one `$FF B 0` by mistake, a gate pauses the charge, Nova restarts, and meanwhile a person wakes then stops the controller with the button
- **THEN** the pause was not offered, Nova reports "paused by Nova (user pause)" and sends no `$FE` before a resume

#### Scenario: Old or unknown version
- **WHEN** a controller `7.1.3`, or one with a version that Nova cannot read, refuses `$FF B 0`
- **THEN** the button is not absent

#### Scenario: Controller replaced or restarted
- **WHEN** the controller restarts after its button was found absent
- **THEN** the button is not absent until the command is refused again in the new sync generation

#### Scenario: Link cut and back
- **WHEN** a gate pause is in force, the link is cut and synced again, and `$FF B 0` is refused again
- **THEN** once Nova's pause is confirmed again, it is offered for a hand-over

#### Scenario: Every reply lost, then a new sync
- **WHEN** none of the attempts of `$FF B 0` gets an answer, and the link later syncs again
- **THEN** `$FF B 0` is sent again in the new sync generation, and two matching `$NK` make the button absent

### Requirement: No local wake without a button
A controller that reports an active state on its own during a user pause SHALL end that pause only if it is known to keep its button: it answered `$FF B 0` with `$OK` since Nova started and `$GE` still showed the button enabled. While the button is owned, absent or not known, the pause SHALL stay and `$FS` SHALL be sent again within 1000 ms, after the end of a command in progress.

#### Scenario: Wake during a user pause
- **WHEN** the button is absent, the user paused the charge and the controller reports state 0x03 on its own
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

#### Scenario: Wake before the button is known absent again
- **WHEN** the button was absent, the user paused the charge, the link is cut and synced again, and the controller reports an active state on its own before it has refused `$FF B 0` twice
- **THEN** the user pause stays and `$FS` is sent again

#### Scenario: Button kept, then found disabled
- **WHEN** the controller kept its button, the button is disabled at a later sync, the user pauses the charge and the controller reports an active state on its own
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

#### Scenario: Wake when every answer about the button was lost
- **WHEN** the button was absent, the user paused the charge, the link is cut and synced again, none of the attempts of `$FF B 0` gets an answer, and the controller wakes on its own 60000 ms later
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

### Requirement: Access and Resume are decided together
Nova SHALL apply a badge start or an eligible remote Resume together with any new permission, or refuse both. A badge start SHALL count as an explicit resume decision, including after a user pause, and SHALL respect the selected mode without starting Boost. Revocation SHALL take effect in the same control turn, including during a start.

#### Scenario: Reached limit
- **WHEN** a limit has been reached in Normal and an eligible badge starts charging again
- **THEN** the reached limit ends and the driver needs no additional command

#### Scenario: Offline start after a pause
- **WHEN** a connected car in Normal is paused by the user, the minimum off time has elapsed, all other conditions allow charging and a valid start tap arrives
- **THEN** the pause ends and Nova requests a start without waiting for automatic resume dwell or any network command

#### Scenario: Reset takes priority
- **WHEN** a factory reset takes the command latch before a badge wake has been sent
- **THEN** the pending wake is cancelled and no later tap starts the charge during the reset

#### Scenario: Remote Resume refused
- **WHEN** an eligible LAN client resumes a connected car with a reached limit during minimum off time or in Off
- **THEN** the command is refused, the limit remains and no grant survives

#### Scenario: Remote Resume at night
- **WHEN** remote start is enabled, a connected car has reached its limit in Solar and a permitted Resume arrives after minimum off time without sun
- **THEN** the limit ends, permission is granted and the charge waits for sun

#### Scenario: Revoked during start
- **WHEN** the granting badge is removed from the list before a pending wake is sent
- **THEN** the target becomes pause and no wake is sent

#### Scenario: Controller already charging
- **WHEN** Nova restarts with RFID required and finds a charging controller after sync
- **THEN** the normal pause path requests sleep and a new badge start still respects the minimum off time

### Requirement: What refuses a badge start
A factory reset, a disabled controller, a link that is not up, stale state and any closed gate SHALL refuse a badge start, except RFID itself, a reached session limit, a wait for the schedule and a permitted current below 6000 mA. A refusal SHALL change nothing. With the current below 6000 mA permission SHALL be granted and the pause SHALL become Nova's own.

#### Scenario: Badge during load shedding
- **WHEN** load shedding holds in Normal a car whose connection Nova reads, a known badge is presented to start and power returns an hour later
- **THEN** permission is granted at the tap and the car starts by the usual automatic resume, with no second tap

#### Scenario: Remote Resume during load shedding
- **WHEN** remote start is enabled and an eligible client resumes while load shedding holds the charge
- **THEN** the command is refused and no permission is given

#### Scenario: Refused local start
- **WHEN** a badge is presented to start in Off, during a factory reset or with a controller fault
- **THEN** no new permission is stored, no limit is cleared and no start is queued

### Requirement: A badge restart respects minimum off time
Nova SHALL defer an otherwise permitted badge start during the 30000 ms minimum off time until that time ends, as for a start from Off. No further tap SHALL be needed. A badge stop SHALL cancel any pending start and close the RFID gate immediately. If the wake was already sent, the normal pause path SHALL request sleep again.

#### Scenario: Stop and restart
- **WHEN** a badge stops charging at t = 0 and requests a restart at t = 10000 ms in Normal with no other impediment
- **THEN** no wake is sent before t = 30000 ms and the car starts then without a third tap

#### Scenario: Cancel a deferred start
- **WHEN** the driver taps to stop before the deferred wake
- **THEN** the pending decision and permission are cleared and no wake is sent when the timer expires

### Requirement: The cause of a pause is reported
A controller held only by the minimum off time SHALL be reported as paused by Nova for that cause, with the time the hold ends. From an accepted `$FE` until the next state reading, a sleeping controller SHALL be reported as paused by Nova (resuming). A sleeping controller SHALL always be reported as paused by Nova, except as "A charger that its vehicle left is reported free at once" says.

#### Scenario: Power restore with the boot lock
- **WHEN** Nova and the controller start together, the controller in state 0x00 with its boot lock, every gate open
- **THEN** the status is "paused by Nova (minimum off time)" with a resume time 30000 ms after Nova's start, and `$SB` is sent at that time, not before

#### Scenario: Cancelled resume leaves a pause of Nova
- **WHEN** the user resumed, and a closing gate cancelled the resume before `$FE` was sent
- **THEN** once the gate reopens the status is "paused by Nova (gate)" with a resume time, and one `$FE` is sent after the resume dwell

#### Scenario: Resume accepted before the state report
- **WHEN** Nova resumes its pause and `$FE` is answered `$OK` before any `$AT` or `$GS` reply shows the new state
- **THEN** the status is "paused by Nova (resuming)" until the next state reading, which decides between "charging" and "paused by Nova (user pause)"

#### Scenario: Resume that waits for the sun
- **WHEN** the user resumed a user pause in mode Solar and the solar cap alone closed the gate before `$FE` was sent
- **THEN** the status is "paused by Nova (gate)", and one `$FE` is sent when the surplus is steady

### Requirement: Pause and resume commands
A pause command in any mode but Off SHALL pause at once until a resume and SHALL NOT be persisted. A resume command SHALL be refused while the mode is Off, a gate is closed (listed; except the sun, the schedule, a reached session limit, a manual start for a car that may be there) or the state is 0xFF, not from `vehicle-wake`. If accepted it SHALL end a user pause and request a resume at once, cancelled by an unexplained sleep, a pause or mode Off; a closing gate makes it Nova's own pause.

#### Scenario: User pause
- **WHEN** the controller charges in mode Normal and the user sends pause
- **THEN** `$FS` is the next control frame, the status is "paused by Nova (user pause)", and no `$FE` is sent after the resume dwell

#### Scenario: User resumes after a sleep that Nova cannot explain
- **WHEN** the controller went to sleep by itself and the user sends resume with every gate open
- **THEN** `$FE` is sent and the status becomes "charging" once the controller reports state 0x03

#### Scenario: Resume with a closed gate
- **WHEN** the heartbeat is unavailable and the user sends resume
- **THEN** the command is refused with reason "gate closed: heartbeat unavailable" and nothing is sent

#### Scenario: Resume cancelled by a closing gate
- **WHEN** resume is accepted while `$SC 16 V` is still pending, and the fault reading goes stale before `$FE` is sent
- **THEN** no `$FE` is sent, and none is sent later without a new resume or the dwell

#### Scenario: Resume with only the session limit reached
- **WHEN** the only closed gate is "session limit reached", the minimum off time has passed, and the user sends resume
- **THEN** the command is accepted and the session limit ends

#### Scenario: Resume that brings the start
- **WHEN** the only closed gate is the manual start, the car is not known absent and the user sends resume
- **THEN** the command is accepted by the rules of `manual-start`

### Requirement: The installer maximum changes in place
Nova SHALL accept a new installer maximum at run time without losing its pause state. In the same call it SHALL clamp the user limits into 6000 mA to the new maximum and recompute the target, so a decrease is the next control command. A maximum below 6000 mA SHALL close the gate "installer configuration invalid" without fault.

#### Scenario: Installer lowers the maximum during a charge
- **WHEN** the charger runs at 32000 mA with a user limit of 32000 mA and the installer maximum becomes 16000 mA
- **THEN** `$SC 16 V` is the next control frame, the permanent limit becomes 16000 mA, and the settings revision is incremented

#### Scenario: User pause kept across an installer change
- **WHEN** a user pause is latched and the installer maximum changes
- **THEN** no `$FE` is sent and the status stays "paused by Nova (user pause)"

#### Scenario: Installer maximum zero
- **WHEN** Nova starts, or the maximum is set, with an installer maximum of 0 mA
- **THEN** nothing panics, the user limit is 6000 mA, and the closed gate "installer configuration invalid" is reported

### Requirement: A sleep that Nova cannot explain is a user pause
Nova SHALL hold as a user pause every transition into sleeping (0xFE), and every first reading of it, that its own pause does not explain. An explained one follows a `$FS` of this controller boot that is pending, or unconfirmed or accepted with no state other than 0xFE read since, a valid hand-over hint, or a dip during a started charge (`manual-start`). A controller still asleep after an answered `$FE`, with no later `$FS`, SHALL be held so too. In Off the status SHALL be "mode Off".

#### Scenario: Local stop during charge
- **WHEN** the controller charges at 16 A in mode Normal and reports state 0xFE on its own (its button is still enabled)
- **THEN** the status is "paused by Nova (user pause)", no `$FE` is sent, and a resume starts the charge at the user limit set meanwhile

#### Scenario: Trailing state report during a pause
- **WHEN** Nova sends `$FS` for mode Off, then receives the `$AT 03` left from a previous `$SC`, then `$OK`, then `$AT FE`
- **THEN** the status is "paused by Nova (mode Off)", and setting mode Normal sends `$FE`

#### Scenario: State report before the pause reply
- **WHEN** Nova sends `$FS` for mode Off and receives `$AT FE` before the `$OK`
- **THEN** the status is "paused by Nova (mode Off)"

#### Scenario: Controller boots asleep
- **WHEN** Nova had paused the controller with an accepted `$FS`, and the controller reboots sending `$AT 00`, then `$AT FE` (delay timer), then `$AB`
- **THEN** the sleep is held as a user pause, because the `$AT 00` ended the previous boot's `$FS`

#### Scenario: Lost reboot into sleep
- **WHEN** Nova paused the controller with an accepted `$FS` for mode Off, and the controller reboots into its delay timer's sleep while every byte it sends is lost, then the link detects the reboot
- **THEN** the first state reading (0xFE, no known previous state) is held under mode Off: no `$FE` and no `$SB` that ends the pause are sent while the mode stays Off, and setting mode Normal (leaving Off) then sends exactly one `$FE`

#### Scenario: Button sleep after a seen button wake under the boot lock
- **WHEN** Nova paused a boot-locked controller with an accepted `$FS` for mode Off, a press wakes it into 0x00 and Nova reads 0x00, then a second press sleeps it again
- **THEN** the status is "paused by Nova (mode Off)": no `$FE` is sent while the mode stays Off, and setting mode Normal then releases the lock if it is still shown and sends one `$FE`

#### Scenario: Held after a controller reboot
- **WHEN** a user pause is latched and the controller reboots into state 0x00 with the boot lock enabled
- **THEN** the status is "paused by Nova (user pause)", not "unknown"

#### Scenario: Sleeping controller at Nova start
- **WHEN** Nova starts in mode Normal without a hand-over hint, nor a started charge after a dip, and the resync finds the controller in state 0xFE
- **THEN** the status is "paused by Nova (user pause)" and no `$FE` is sent

#### Scenario: Local stop survives a link flap
- **WHEN** the controller was stopped locally, then the link goes down and recovers with a new sync generation
- **THEN** no `$FE` is sent after the resync

#### Scenario: Gate blip does not undo a local stop
- **WHEN** the controller was stopped locally, then the state reading goes stale (fault gate closed) and is fresh again 5000 ms later
- **THEN** no `$FE` is sent, even after the resume dwell

#### Scenario: Controller reboot keeps a local stop
- **WHEN** the controller was stopped locally, then reboots with the boot lock enabled and reports state 0x00
- **THEN** `$FS` is sent, `$SB` only by "The boot lock does not outlast a pause", and no `$FE` until a resume decision

#### Scenario: Local wake with a button that Nova does not own
- **WHEN** the controller keeps its button, was stopped locally and then reports state 0x03 on its own
- **THEN** the status is "charging" and a later local stop is again respected

#### Scenario: Wake without a button
- **WHEN** the button is owned or absent, a sleep is held as a user pause, and the controller reports state 0x03 on its own
- **THEN** `$FS` is sent within 1000 ms and the user pause stays

#### Scenario: Nova restarted in Off, then Normal behind a closed gate
- **WHEN** the mode is Off, Nova restarts, the user chooses Normal while load shedding allows less than 6000 mA, and the cap then comes back
- **THEN** the status is "paused by Nova (gate)", and one `$FE` is sent after the resume dwell, without a resume

#### Scenario: Controller reboot with its first notice lost
- **WHEN** Nova holds the controller for load shedding, it reboots, only `$AB` is received, Nova's `$FS` is accepted again, and the cap then comes back
- **THEN** the pause stays Nova's own, and one `$FE` is sent after the resume dwell

#### Scenario: Normal chosen before the first reading
- **WHEN** the mode is Off, Nova restarts, and the user chooses Normal before the first state reading, which shows 0xFE
- **THEN** the sleep is held as a user pause, and a resume starts the charge

#### Scenario: Nova restarted during a charge pause of the user
- **WHEN** the user paused, Nova restarts, and every gate is open
- **THEN** the status is "paused by Nova (user pause)" and no `$FE` is sent until a resume

### Requirement: A sleep reported while the link is down is a user pause
From the moment the link goes down until it is synced again or a controller reboot is handled, an `$AT FE` SHALL be held as a user pause, and a pending resume SHALL have no effect. Exception: an `$AT FE` that Nova's `$FS`, unsettled at the drop, explains, unless it shows the boot-lock flag 0x4000 again after the lock was seen released. When the last reading was already 0xFE and no press can act at the controller, nothing SHALL change.

#### Scenario: Sleep reported while the link is down
- **WHEN** the controller was stopped locally, a resume is accepted while the line is cut, the link goes down, the controller reboots unseen into its boot lock, a press sleeps it and its `$AT FE` reaches Nova while the link is down, then the controller reboots unseen again into 0x00
- **THEN** a user pause is held and the resume has no effect: after the resync no `$FE` and no `$SB` that ends the pause are sent until a new resume decision

#### Scenario: Own pause reported while the link is down
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line and the link goes down, then the controller's `$AT FE` arrives while the link is still down
- **THEN** the sleep is attributed to Nova: after the resync the status is "paused by Nova (mode Off)" and setting mode Normal sends `$FE`

#### Scenario: Own pause lost, then a reboot into the boot lock
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line, the controller sleeps by itself, reboots unseen into its boot lock, and a press sleeps it with an `$AT FE` showing the flag 0x4000 while the link is down
- **THEN** the sleep is held under mode Off: no `$FE` and no `$SB` that ends the pause are sent until a resume or a change from Off

#### Scenario: Local stop during the resync after a cut
- **WHEN** Nova holds the controller paused for a closed gate, the link goes down, a local wake is lost on the cut line, the probe is answered, and the controller is stopped locally before the resync ends, its `$AT FE` received
- **THEN** a user pause is held: once the gate is open no `$FE` is sent until a resume decision, and the status is "paused by Nova (user pause)"

#### Scenario: Reboot handled during the resync after a cut
- **WHEN** mode Off holds the controller paused, the link goes down, and `$AT 00` then `$AB` arrive during the resync that follows, so that Nova's `$FS` is sent again and answered by `$OK` and an `$AT FE`
- **THEN** the pause is Nova's: the status is "paused by Nova (mode Off)"

#### Scenario: Own pause reported during the resync after a cut
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line, the link goes down, the probe is answered, and the controller's `$AT FE` arrives before the resync ends
- **THEN** the sleep is attributed to Nova, as while the link is down

#### Scenario: Link flap over a pause of Nova
- **WHEN** Nova holds the controller paused for a closed gate, the link goes down and the resync ends with a `$GS` in state 0xFE, no `$AT` received
- **THEN** the pause stays Nova's, and `$FE` is sent once the gate is open and the dwell is over

#### Scenario: Vehicle plugged in during a cut
- **WHEN** Nova holds the controller for a closed gate, the button is owned or absent, the link is down, and a plug-in makes the controller report `$AT FE`
- **THEN** the pause stays Nova's own, and `$FE` is sent once the gate is open and the dwell is over

### Requirement: A cancelled resume becomes Nova's own pause
A resume decision cancelled by a closing gate before the controller is read awake SHALL leave Nova's own pause, whether or not its `$FE` was sent: the charge SHALL start by the usual resume rules once the gate is open. A pause command or mode Off SHALL win over it.

#### Scenario: Gate closed after an unanswered `$FE`
- **WHEN** the user resumes with every gate open, the `$FE` gets no reply or a bare `$NK`, and a gate closes before `$FE` is sent again
- **THEN** the status is "paused by Nova (gate)", and one `$FE` is sent once the gate has stayed open for the resume dwell and the minimum off time has passed

#### Scenario: Gate closed right after an accepted `$FE`
- **WHEN** `$FE` is answered `$OK`, a gate closes before any state reading, and Nova's `$FS` is accepted
- **THEN** the status is "paused by Nova (gate)", and the charge resumes after the dwell once the gate reopens

#### Scenario: Lost `$FE` that did wake the controller
- **WHEN** the user resumed, the controller woke on the `$FE` but its reply was lost, and a gate closes before Nova reads the new state
- **THEN** `$FS` is sent for the gate, and the charge resumes after the dwell once the gate reopens

#### Scenario: Pause after an unanswered `$FE`
- **WHEN** the user resumes, the `$FE` gets no reply, and the user pauses
- **THEN** `$FS` is sent and no `$FE` is sent until a new resume

#### Scenario: Cloud after an unanswered `$FE`
- **WHEN** a resume is accepted in mode Solar, its `$FE` is sent and not answered, and the surplus is lost
- **THEN** the solar cap is 6000 mA and the gate stays open until the outcome is read, 15000 ms at most

#### Scenario: Load shedding during a badge start
- **WHEN** a badge ends a user pause during the minimum off time and load shedding closes before the `$FE`
- **THEN** the pause is Nova's own, and one `$FE` follows the return of power by the usual resume rules

### Requirement: The end of the update hold only reopens its gate
Ending the update hold SHALL only reopen the gate "firmware update". The pause then ends by the existing resume rules, and a user pause or mode Off stays.

#### Scenario: Hold released
- **WHEN** Nova paused the controller for the update hold at t = 0 and the hold ends at t = 10000 ms with every other gate open
- **THEN** no `$FE` is sent before t = 40000 ms, and one `$FE` is sent after it if every gate stayed open

#### Scenario: User pause kept across the hold
- **WHEN** a user pause is latched before the hold and the hold ends
- **THEN** no `$FE` is sent and the status stays "paused by Nova (user pause)"

### Requirement: Nova hands over only a confirmed gate pause
Nova's charging core SHALL offer its pause for a hand-over only while the link is up, a fresh reading shows the controller sleeping with its boot lock released, Nova itself paused it for a closed gate (the dwell after it included), Nova owns the button or the button is absent, and a state reading received after the controller accepted Nova's latest `$FS` showed it sleeping. It SHALL NOT offer it during a user pause, mode Off or a pending resume.

#### Scenario: User pause held before the gate closed
- **WHEN** the controller was stopped locally, a gate then closes, and Nova's `$FS` is accepted by the sleeping controller
- **THEN** the pause is never offered for a hand-over

#### Scenario: Taken-over pause not yet confirmed
- **WHEN** Nova took over a pause from the previous run and the controller has not yet accepted a `$FS` of this run
- **THEN** the pause is not offered for a hand-over

#### Scenario: Second crash before the taken-over pause is confirmed
- **WHEN** a boot took over a pause and the unit panics again before the controller accepted a `$FS` of that boot and a reading followed
- **THEN** the next boot finds no note and reports "paused by Nova (user pause)"

#### Scenario: No note after a refused resume
- **WHEN** the controller sleeps, held as a user pause, and refuses the user's resume (`$NK`), and a held Nova upload's `$FS` reaches the sleeping controller and the unit restarts before the next state reading
- **THEN** there is no note, and the new image reports the sleeping controller as "paused by Nova (user pause)"

#### Scenario: Pause before the boot lock is released
- **WHEN** the controller rebooted, a gate has stayed closed since, and Nova's `$FS` is accepted and confirmed while the readings still show the boot lock
- **THEN** the pause is not offered for a hand-over

#### Scenario: Restart on a controller without a button
- **WHEN** the button is absent, load shedding paused the charge, the pause is confirmed, Nova restarts, and load shedding then allows 16000 mA
- **THEN** the status is "paused by Nova" from the first reading on, and one `$FE` is sent after the minimum off time and the dwell, without a user resume

#### Scenario: Restart before the button is known
- **WHEN** a gate pause is in force and `$FF B 0` has not been answered yet in this sync generation
- **THEN** the pause is not offered for a hand-over

#### Scenario: Button present and not owned
- **WHEN** the controller keeps its button and Nova restarts during a gate pause
- **THEN** there is no hand-over, and the new run reports "paused by Nova (user pause)"

#### Scenario: User pause on a controller without a button
- **WHEN** the button is absent, the user paused the charge and Nova restarts
- **THEN** the new run reports "paused by Nova (user pause)" and sends no `$FE` until a resume

### Requirement: A Nova restart ends no user pause
When the controller stays asleep across a Nova restart, planned or not, and a user pause or mode Off was in force at the restart, Nova SHALL send no `$FE` until a resume decision or a change from Off made after the restart. Exception: a started charge after a dip of the supply (`manual-start`).

#### Scenario: User pause before a restart
- **WHEN** the user pauses the charge during a load shedding stop, Nova restarts, and load shedding then allows 16000 mA
- **THEN** no `$FE` is sent until a resume

### Requirement: A resume that waits for the sun can be undone
While a charge waits for the sun, until its `$FE` is sent, a pause command SHALL become a user pause. So SHALL a short press, when an earlier press had ended a user pause and nothing followed it but the wait. Any other short press SHALL stay a resume.

#### Scenario: Second press at night
- **WHEN** a press at 21:00 ended a user pause without sun, and a second press comes at 21:01
- **THEN** the status is "paused by Nova (user pause)", and the morning sun starts nothing

#### Scenario: Pause ended by mistake
- **WHEN** a press without sun ended the pause of an unexplained sleep, and a second press or a pause command follows
- **THEN** the status is a user pause, and only a new resume ends it

#### Scenario: Second press during the dwell
- **WHEN** a press ended a user pause at night and a second press comes in the morning, during the resume dwell
- **THEN** no `$FE` is sent and the status is a user pause

#### Scenario: Press with nothing to undo
- **WHEN** Nova waits for the sun, the user has paused nothing, and one or two short presses arrive
- **THEN** the charge still starts by itself when the surplus is steady

#### Scenario: Third press
- **WHEN** a third press follows the second one
- **THEN** it is a resume again, and the charge waits for the sun

### Requirement: Leaving mode Off ends a user pause
A mode change from Off to another mode SHALL end a user pause. Accepted with every other gate open, on a controller not reported disabled, it SHALL count as a resume decision; with a gate closed the charge SHALL start by the rules of Nova's own pause. Nova SHALL NOT change the persisted mode itself.

#### Scenario: Normal after Off with the controller found asleep
- **WHEN** Nova started with the controller asleep, and the user sets mode Off then mode Normal more than 30000 ms after the off time started, with every gate open
- **THEN** exactly one `$FE` is sent and the status becomes "charging" once the controller reports state 0x03

#### Scenario: Normal without Off keeps a user pause
- **WHEN** the status is "paused by Nova (user pause)" in mode Normal and the user sets mode Normal again
- **THEN** no `$FE` is sent and the status stays "paused by Nova (user pause)"

#### Scenario: Normal after Off with a closed gate
- **WHEN** the status is "paused by Nova (user pause)", mode Off is set, and mode Normal is set while the state reading is stale
- **THEN** no `$FE` is sent before the reading is fresh again, and one is sent after the resume dwell

#### Scenario: Normal after Off on a disabled controller resumes nothing
- **WHEN** the status is "paused by Nova (user pause)", mode Off is set, the controller reports state 0xFF, and mode Normal is set
- **THEN** no `$FE` is sent while the controller reports state 0xFF

#### Scenario: Deferred resume cancelled by a gate
- **WHEN** the status is "paused by Nova (user pause)", mode Off then mode Normal are set inside the minimum off time, and a gate closes before the deferred `$FE` is sent, then reopens
- **THEN** the status is "paused by Nova (gate)", and exactly one `$FE` is sent after the resume dwell

#### Scenario: Solar after Off with enough sun
- **WHEN** the status is "paused by Nova (user pause)", mode Off is set, and mode Solar is set more than 30000 ms later while the surplus allows 8 A steadily
- **THEN** exactly one `$FE` is sent once 60 s of surplus and the resume dwell have passed, after `$SC` was applied for the solar target

#### Scenario: Solar after Off at night
- **WHEN** the status is "paused by Nova (user pause)", mode Off is set, and mode Solar is set at night
- **THEN** no `$FE` is sent in the night, the status is a pause by Nova for lack of sun, and exactly one `$FE` is sent when the surplus is steady

#### Scenario: Solar after Off with another gate closed
- **WHEN** the status is "paused by Nova (user pause)", mode Off is set, and mode Solar is set while the state reading is stale
- **THEN** no `$FE` is sent before the reading is fresh again, then the sun decides

### Requirement: Choosing Solar or Scheduled ends a user pause
A change to mode Solar or Scheduled from another mode SHALL end a user pause: the sun or the schedule decides from there, and Nova's own pause ends by its usual rules. Neither the same mode set again nor a change to mode Normal SHALL end a pause.

#### Scenario: Scheduled ends a user pause
- **WHEN** a user pause is in force in mode Normal or Solar and the user sets mode Scheduled
- **THEN** the charge starts during a slot once the minimum off time has passed; outside the slots the status is a pause by Nova and `$FE` is sent at the next slot

#### Scenario: Solar ends a user pause
- **WHEN** a user pause is in force in mode Normal and the user sets mode Solar
- **THEN** exactly one `$FE` is sent once the surplus is steady; without sun the status is a pause by Nova until then

#### Scenario: Same mode again, or Normal
- **WHEN** a user pause is in force in mode Solar or Scheduled and the same mode is set again, or mode Normal
- **THEN** the pause stays and no `$FE` is sent

#### Scenario: Scheduled after a Nova restart
- **WHEN** the user paused in mode Normal, Nova restarts, and the user sets mode Scheduled outside the slots
- **THEN** the status is a pause by Nova for the schedule, and `$FE` is sent at the next slot

### Requirement: The boot lock does not outlast a pause
When Nova pauses a controller that shows its boot lock, whatever the pause, Nova SHALL ask for the release of the lock while the controller sleeps, once the minimum off time has passed. The release SHALL end no pause: a user pause and Off SHALL stay, and `$FE` SHALL follow only by the resume rules. Exceptions: "What keeps the boot lock during a pause". Any other `$SB` is one "that ends the pause".

#### Scenario: Controller then Nova restarted
- **WHEN** the mode is Off, the controller restarts without a vehicle, then Nova
- **THEN** `$FS`, then `$SB` are sent once the minimum off time has passed, no `$FE` is sent, and the status is "paused by Nova (mode Off)"

#### Scenario: User pause, then both restarted
- **WHEN** the mode is Normal with every gate open, the user pauses, the controller restarts, then Nova
- **THEN** the status is "paused by Nova (user pause)", `$FS`, then `$SB` are sent once the minimum off time has passed, and only a resume sends `$FE`

#### Scenario: Off or user pause under the lock
- **WHEN** the controller alone reboots into its boot lock in mode Off, or during a user pause
- **THEN** `$FS`, then `$SB` are sent, the mode or the user pause is unchanged, no `$FE` is sent, and the vehicle is reported connected or not

#### Scenario: Load shedding under the lock
- **WHEN** the controller reboots into its boot lock while load shedding allows less than 6000 mA, with or without a missing badge
- **THEN** `$FS`, then `$SB` are sent, and no `$FE` is sent while the cap is below 6000 mA

#### Scenario: Pause right before the release
- **WHEN** the release is due for a wait and the user chooses Off or a pause before `$SB` is sent
- **THEN** the lock is released, the controller stays asleep, and the choice is kept

#### Scenario: Power cut with a limit reached
- **WHEN** power returns with a session limit reached, and the controller starts in state 0x00 with its boot lock
- **THEN** `$FS` is sent, then `$SB` once state 0xFE is read and the minimum off time has passed, no `$FE` is sent, and the vehicle is reported connected or not

#### Scenario: Controller that wakes after the release
- **WHEN** the lock was released during a wait and the controller reports state 0x02 or 0x03 on its own
- **THEN** `$FS` is sent again within 1000 ms

#### Scenario: Second press after the release
- **WHEN** a short press ended a user pause at night in mode Solar on a locked controller, the lock is then released, and a second press follows
- **THEN** the status is a user pause, as without the release, and the morning sun starts nothing

#### Scenario: Power cut before a slot
- **WHEN** power returns at 14:00 in mode Scheduled with a slot at 22:00, and the controller starts with its boot lock
- **THEN** `$FS`, then `$SB` are sent, no `$FE` is sent before 22:00, and an unplug in the afternoon is seen

#### Scenario: Power cut before a slot without a button
- **WHEN** the button is absent, power returns at 14:00 in mode Scheduled with a slot at 22:00, and the controller starts with its boot lock
- **THEN** `$FS`, then `$SB` are sent, and no `$FE` is sent before 22:00

#### Scenario: Power returns with RFID required
- **WHEN** Nova pauses a locked controller for RFID alone or alongside a schedule wait, with an absent button and no delay timer
- **THEN** after confirmed sleep and the minimum off time the usual sleeping release allows vehicle detection, with no wake or grant

### Requirement: What keeps the boot lock during a pause
During a pause Nova SHALL keep the boot lock while the controller reports a fault or its state is not fresh, the heartbeat is not available, the controller is not supported, the installer record is unreadable, a firmware update holds the charge, the controller has a button that Nova does not own or does not know yet, or its delay timer is enabled.

#### Scenario: Gate that keeps the lock
- **WHEN** a session limit is reached and the installer record is unreadable, a firmware update holds the charge, or the fault reading is stale
- **THEN** no `$SB` is sent while that gate is closed, and it is sent once the gate is open

#### Scenario: Delay timer enabled on the controller
- **WHEN** power returns with a session limit reached, and the controller boots in 0x00 with its lock and its delay timer enabled, inside its time window
- **THEN** `$FS` is sent, no `$SB` is sent, the controller stays asleep, and a resume starts the charge

#### Scenario: Button present and not owned during a pause
- **WHEN** the controller has a button that Nova does not own, and power returns in mode Scheduled before a slot
- **THEN** no `$SB` is sent before the resume

### Requirement: A wake during a link cut ends no user pause
A wake of the controller that is reported before the link is synced again, or first read by that sync, SHALL NOT end a user pause, whether or not a sleep was reported before it in the same resync: it may be a controller restart that nobody saw. This applies to a resync after a link cut, after a controller reboot and after an installer command. The scenario "Local wake with a button that Nova does not own" applies to a synced link.

#### Scenario: Stop and wake in the same cut
- **WHEN** the link is down, the controller stops on its own and its `$AT FE` reaches Nova, then the controller wakes before the link is synced again
- **THEN** the user pause stays and `$FS` is sent after the sync

#### Scenario: Press after the cut
- **WHEN** a user pause was kept that way, the controller keeps its button, it sleeps again with the link synced, and a press then wakes it
- **THEN** the user pause ends and the status is "charging"

#### Scenario: Second restart in one resync
- **WHEN** the user paused the charge, the controller keeps its button and has no boot lock, its reboot is handled, Nova's `$FS` sent again is followed by `$AT FE`, and the controller restarts again with nothing received before the `$GS` that ends the resync, which shows state 0x03
- **THEN** the user pause stays and `$FS` is sent after the sync, with or without a link cut before the first reboot

#### Scenario: Wake in the resync after an installer command
- **WHEN** the user paused the charge, an installer command starts a resync, an `$AT FE` is received during it, and the `$GS` that ends it shows an active state
- **THEN** the user pause stays and `$FS` is sent after the sync

### Requirement: A charger that its vehicle left is reported free at once
With the vehicle known to be absent and every gate open, a pause that only waits for the resume dwell, the minimum off time or the wake of the controller SHALL be reported as disconnected. No resume time SHALL then be given. An unknown vehicle presence, or a controller under its boot lock, SHALL change nothing.

#### Scenario: Unplugged after a reached limit
- **WHEN** a session limit paused the charge and the vehicle is unplugged
- **THEN** the status is "disconnected" once the limit has ended, while the controller still sleeps, and the pause can still be handed over to the next Nova start

#### Scenario: Unplugged in mode Off or during a user pause
- **WHEN** the vehicle is unplugged in mode Off or during a user pause
- **THEN** the status stays "paused by Nova" with that cause

#### Scenario: Vehicle not seen under the boot lock
- **WHEN** the controller sleeps under its boot lock with a vehicle plugged in, and every gate is open
- **THEN** the status is "paused by Nova" until the controller wakes
