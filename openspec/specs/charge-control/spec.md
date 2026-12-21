# charge-control Specification

## Purpose

Defines how Nova turns controller observations, user commands and the constraint resolver into the run/pause and current it asks the controller for, which state it reports, and which events it emits for the API and for settings persistence.

## Requirements

### Requirement: Charge status comes from fresh observations
Nova SHALL report a charge status (unknown, disconnected, connected, charging, paused by Nova with its cause: mode Off, user pause, gate, minimum off time or resuming; paused externally; disabled; fault) from the latest controller observations. Before the first completed resync, while the link is down, or when the state reading is older than its maximum age, the status SHALL be unknown. Each measured value SHALL carry its observation time and a stale flag.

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
- **WHEN** the controller reports state 0xFF
- **THEN** the status is "disabled" and neither `$FS` nor `$FE` is sent

### Requirement: Pause cause is reported
A controller held only by the minimum off time SHALL be reported as paused by Nova for that cause, with the time the hold ends. From an accepted `$FE` until the next state reading, a sleeping controller SHALL be reported as paused by Nova (resuming). A sleeping controller that Nova neither paused nor is resuming SHALL be reported as paused externally, since only a resume decision ends it.

#### Scenario: Power restore with the boot lock
- **WHEN** Nova and the controller start together, the controller in state 0x00 with its boot lock, every gate open
- **THEN** the status is "paused by Nova (minimum off time)" with a resume time 30000 ms after Nova's start, and `$SB` is sent at that time, not before

#### Scenario: Cancelled resume leaves an external stop
- **WHEN** the user resumed an external stop and a closing gate cancelled the resume before `$FE` was sent
- **THEN** once the gate reopens the status is "paused externally" with no resume time, and no `$FE` is sent

#### Scenario: Resume accepted before the state report
- **WHEN** Nova resumes its pause and `$FE` is answered `$OK` before any `$AT` or `$GS` reply shows the new state
- **THEN** the status is "paused by Nova (resuming)" until the next state reading, which decides between "charging" and "paused externally"

### Requirement: Target follows every input
Nova SHALL recompute the controller target from the resolver after every controller input, command and clock tick, and at least once per 1000 ms without input, tagged with the current sync generation. The link SHALL act only on the target computed from its latest snapshot.

#### Scenario: Target refreshed without input
- **WHEN** the link is synced, charging at 16 A, and no byte or command arrives for 30000 ms
- **THEN** a target of the current generation is set at least once per 1000 ms and heartbeat pulses continue

#### Scenario: Fault clears without a pause
- **WHEN** the controller reported GFCI fault state 0x06, the target was pause, and an `$AT` reports state 0x03 with the fault gone
- **THEN** the next control frame is not `$FS`, and the target is run at the permitted current

### Requirement: Never above the permitted current
Every run target SHALL be the resolver's controller target for the latest inputs. Nova SHALL NOT ask the controller for a current above the permitted current, including across resyncs, controller reboots and commands.

#### Scenario: Cable cap below the user limit
- **WHEN** the user limit is 32000 mA and the cable cap 20000 mA
- **THEN** every `$SC n V` sent has n ≤ 20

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

### Requirement: Explicit pause and resume commands
A pause command in mode Normal SHALL pause at once until a resume and SHALL NOT be persisted. A resume command SHALL be refused while the mode is Off, any gate is closed (the reason lists them) or the controller is disabled. An accepted resume SHALL end a user pause or an external stop and request an immediate resume, cancelled by a closing gate, a new external stop, a pause or mode Off.

#### Scenario: User pause
- **WHEN** the controller charges in mode Normal and the user sends pause
- **THEN** `$FS` is the next control frame, the status is "paused by Nova (user pause)", and no `$FE` is sent after the resume dwell

#### Scenario: User resumes an external stop
- **WHEN** the controller went to sleep by itself and the user sends resume with every gate open
- **THEN** `$FE` is sent and the status becomes "charging" once the controller reports state 0x03

#### Scenario: Resume with a closed gate
- **WHEN** the heartbeat is unavailable and the user sends resume
- **THEN** the command is refused with reason "gate closed: heartbeat unavailable" and nothing is sent

#### Scenario: Resume cancelled by a closing gate
- **WHEN** resume is accepted while `$SC 16 V` is still pending, and the fault reading goes stale before `$FE` is sent
- **THEN** no `$FE` is sent, and none is sent later without a new resume or the dwell

### Requirement: Nova owns the controller button
After each resync, when the controller settings show its button enabled, Nova SHALL request once the read-verified `$FF B 0`, so presses arrive as `$AN`. In mode Normal a short press SHALL pause in states 0x02/0x03 and act as a resume in any paused or held state; otherwise (state 0x01, a fault, 0x00 not held), in mode Off, and for a long press it SHALL only be reported.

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
- **WHEN** an external stop is latched, the controller rebooted into state 0x00 with the boot lock, and `$AN 0` arrives with every gate open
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
- **WHEN** `$FF B 0` is refused with `$NK` (controller built without `BTN_MENU`) and a local press later makes the controller report state 0xFE
- **THEN** a "controller button not under Nova control" warning was emitted and the stop is latched as external

#### Scenario: Local resume ends a user pause
- **WHEN** the button is not owned, the user paused with a pause command whose `$FS` was accepted in this controller boot, and a local press makes the controller report state 0x03
- **THEN** the user pause ends and no `$FS` is sent again

#### Scenario: Controller wake does not end a user pause
- **WHEN** the button is owned, the user paused with a pause command, and the controller reports state 0x03 on its own (delay timer)
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

#### Scenario: Short press during a fault
- **WHEN** the controller is in fault state 0x06 and `$AN 0` arrives
- **THEN** no control frame is sent and the press is reported

### Requirement: Nova resumes only what it paused or the user resumes
Nova SHALL end a pause (by `$FE`, or by releasing the boot lock while a pause is held) only in mode Normal with every gate open and no user pause, and either after an accepted resume or mode change from Off, or, with no external stop, when Nova paused it itself and every gate has stayed open for the resume dwell (default 30000 ms) since they last reopened. Pausing SHALL never wait.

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

### Requirement: Off then Normal is a resume
A mode change from Off to Normal accepted with every other gate open, on a controller not reported disabled, SHALL count as a resume decision that also ends an external stop (owner decision 2026-12-13); with a gate closed it SHALL end only a user pause. A mode change to Normal that does not leave Off SHALL end no pause. Nova SHALL NOT change the persisted mode by itself. A resume decision cancelled before its `$FE` is sent SHALL leave the external stop it ended latched.

#### Scenario: Normal after Off resumes an external stop
- **WHEN** the status is "paused externally" because Nova started with the controller asleep, and the user sets mode Off then mode Normal more than 30000 ms after the off time started, with every gate open
- **THEN** exactly one `$FE` is sent and the status becomes "charging" once the controller reports state 0x03

#### Scenario: Normal without Off keeps an external stop
- **WHEN** the status is "paused externally" in mode Normal and the user sets mode Normal again
- **THEN** no `$FE` and no `$SB` are sent and the status stays "paused externally"

#### Scenario: Normal after Off with a closed gate keeps an external stop
- **WHEN** the status is "paused externally", mode Off is set, and mode Normal is set while the state reading is stale
- **THEN** no `$FE` is sent, and none and no `$SB` once the reading is fresh again, nor after a controller reboot into its boot lock

#### Scenario: Normal after Off on a disabled controller resumes nothing
- **WHEN** the status is "paused externally", mode Off is set, the controller reports state 0xFF, and mode Normal is set
- **THEN** no `$FE` and no `$SB` are sent, and the stop still holds the boot lock after a controller reboot

#### Scenario: Deferred resume cancelled by a gate keeps the external stop
- **WHEN** the status is "paused externally", mode Off then mode Normal are set inside the minimum off time, and a gate closes before the deferred `$FE` is sent, then reopens
- **THEN** the status stays "paused externally", no `$FE` and no `$SB` are sent, also after a controller reboot into its boot lock, and a later Off then Normal sends exactly one `$FE`

### Requirement: Pause ownership survives a link cut
A link cut alone SHALL NOT change who paused the controller. Each resume decision SHALL send at most one `$FE` that gets a final answer; a controller still sleeping after it is then a stop only a new resume decision ends (a resume command, a short press, or a mode change from Off to Normal).

#### Scenario: Nova pause survives a link flap
- **WHEN** Nova paused the controller for mode Off, the link goes down and resyncs, and the user sets mode Normal after the minimum off time
- **THEN** the status after the resync is "paused by Nova (mode Off)", and `$FE` is sent when mode Normal is accepted

#### Scenario: One resume per decision
- **WHEN** Nova resumes its own pause after the dwell and the controller answers `$FE` with `$OK` (or `$NK`) but stays in state 0xFE
- **THEN** exactly one `$FE` is sent, the status becomes "paused externally", and a later resume command sends one more `$FE`

### Requirement: Minimum off time before a resume
Nova SHALL NOT send `$FE`, nor release the boot lock while a pause is held, within 30000 ms of the start of the off time, whatever the path (command, button, mode change, automatic resume). A resume command inside that time SHALL be refused with the remaining seconds; a mode change to Normal SHALL be accepted and its resume deferred. Pausing SHALL never wait.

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

### Requirement: The off time starts when the relay may open
The off time SHALL start at Nova's start; at a `$FS` sent while the controller was last known in state 0x01 to 0x03 (the re-send after `$AB` included); at an observed 0x02/0x03 → 0xFE transition; and at a controller reboot from state 0x02 or 0x03. A `$FE` or `$SB` not yet followed by a state reading SHALL count as state 0x03. Other `$FS` (to state 0x00 or sleeping) SHALL NOT restart it. Inside the off time Nova SHALL NOT release the boot lock, even with no pause latched yet.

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

### Requirement: Installer maximum changes in place
Nova SHALL accept a new installer maximum at run time without losing its pause and stop state. In the same call it SHALL clamp the user limits into 6000 mA to the new maximum and recompute the target, so a decrease is the next control command. A maximum below 6000 mA SHALL close the gate "installer configuration invalid" without fault.

#### Scenario: Installer lowers the maximum during a charge
- **WHEN** the charger runs at 32000 mA with a user limit of 32000 mA and the installer maximum becomes 16000 mA
- **THEN** `$SC 16 V` is the next control frame, the permanent limit becomes 16000 mA, and the settings revision is incremented

#### Scenario: External stop kept across an installer change
- **WHEN** an external stop is latched and the installer maximum changes
- **THEN** no `$FE` is sent and the status stays "paused externally"

#### Scenario: Installer maximum zero
- **WHEN** Nova starts, or the maximum is set, with an installer maximum of 0 mA
- **THEN** nothing panics, the user limit is 6000 mA, and the closed gate "installer configuration invalid" is reported

### Requirement: External stops are respected
A transition into sleeping (0xFE) SHALL latch an external stop unless the latest `$FS` of the current controller boot is pending, or is unconfirmed or accepted with no state other than 0xFE read since (design D5). A first 0xFE reading with no known previous state (Nova start, lost reboot) SHALL latch one regardless. It SHALL be reported as "paused externally"; Nova SHALL NOT resume it nor release the boot lock until a resume decision. A reboot SHALL NOT clear it; a later active state SHALL.

#### Scenario: Local stop during charge
- **WHEN** the controller charges at 16 A in mode Normal and reports state 0xFE on its own (its button is still enabled)
- **THEN** the status is "paused externally", no `$FE` is sent, and later user limit changes still send `$SC n V`

#### Scenario: Trailing state report during a pause
- **WHEN** Nova sends `$FS` for mode Off, then receives the `$AT 03` left from a previous `$SC`, then `$OK`, then `$AT FE`
- **THEN** the status is "paused by Nova (mode Off)", not "paused externally", and setting mode Normal sends `$FE`

#### Scenario: State report before the pause reply
- **WHEN** Nova sends `$FS` for mode Off and receives `$AT FE` before the `$OK`
- **THEN** the status is "paused by Nova (mode Off)", not "paused externally"

#### Scenario: Controller boots asleep
- **WHEN** Nova had paused the controller with an accepted `$FS`, and the controller reboots sending `$AT 00`, then `$AT FE` (delay timer), then `$AB`
- **THEN** the stop is latched as external, because the `$AT 00` ended the previous boot's `$FS`

#### Scenario: Lost reboot into sleep
- **WHEN** Nova paused the controller with an accepted `$FS` for mode Off, and the controller reboots into its delay timer's sleep while every byte it sends is lost, then the link detects the reboot
- **THEN** the first state reading (0xFE, no known previous state) latches an external stop: no `$FE` and no `$SB` are sent while the mode stays Off, and setting mode Normal (leaving Off) then sends exactly one `$FE`

#### Scenario: Button sleep after a seen button wake under the boot lock
- **WHEN** Nova paused a boot-locked controller with an accepted `$FS` for mode Off, a press wakes it into 0x00 and Nova reads 0x00, then a second press sleeps it again
- **THEN** the stop is latched as external: no `$SB` and no `$FE` are sent while the mode stays Off, and setting mode Normal (leaving Off) then releases the lock and sends one `$FE`

#### Scenario: Held after a controller reboot
- **WHEN** an external stop is latched and the controller reboots into state 0x00 with the boot lock enabled
- **THEN** the status is "paused externally", not "unknown"

#### Scenario: Sleeping controller at Nova start
- **WHEN** Nova starts in mode Normal and the resync finds the controller in state 0xFE
- **THEN** the status is "paused externally" and no `$FE` is sent

#### Scenario: Local stop survives a link flap
- **WHEN** the controller was stopped locally, then the link goes down and recovers with a new sync generation
- **THEN** no `$FE` is sent after the resync

#### Scenario: Gate blip does not undo a local stop
- **WHEN** the controller was stopped locally, then the state reading goes stale (fault gate closed) and is fresh again 5000 ms later
- **THEN** no `$FE` is sent, even after the resume dwell

#### Scenario: Controller reboot keeps a local stop
- **WHEN** the controller was stopped locally, then reboots with the boot lock enabled and reports state 0x00
- **THEN** `$SC n V` may be sent but no `$SB` and no `$FE` are sent until a resume decision

#### Scenario: Local resume ends the stop
- **WHEN** the controller was stopped locally and then reports state 0x03 on its own
- **THEN** the status is "charging" and a later local stop is again respected

### Requirement: A sleep reported while the link is down is external
An `$AT FE` received while the link is down SHALL latch an external stop, and a pending resume SHALL have no effect, whether or not a reboot is detected. Exception (design D5): when Nova's `$FS` was still unsettled at the drop (pending, or unconfirmed with no state read since), that `$AT` is Nova's, unless it shows the boot-lock flag 0x4000 again after the lock was seen released.

#### Scenario: Sleep reported while the link is down
- **WHEN** the controller was stopped locally, a resume is accepted while the line is cut, the link goes down, the controller reboots unseen into its boot lock, a press sleeps it and its `$AT FE` reaches Nova while the link is down, then the controller reboots unseen again into 0x00
- **THEN** an external stop is latched and the resume has no effect: after the resync no `$SB` and no `$FE` are sent until a new resume decision; without that `$AT FE` the outcome is the same, because the gate the cut closed cancelled the resume before its lost `$FE` got an answer (requirement "A resume cancelled without a final answer keeps the external stop")

#### Scenario: Own pause reported while the link is down
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line and the link goes down, then the controller's `$AT FE` arrives while the link is still down
- **THEN** the sleep is attributed to Nova: after the resync the status is "paused by Nova (mode Off)" and setting mode Normal sends `$FE`

#### Scenario: Own pause lost, then a reboot into the boot lock
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line, the controller sleeps by itself, reboots unseen into its boot lock, and a press sleeps it with an `$AT FE` showing the flag 0x4000 while the link is down
- **THEN** the sleep is external: no `$SB` and no `$FE` are sent until a resume decision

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

### Requirement: Temporary limit across a restart
A temporary limit SHALL end at an absolute wall-clock time and SHALL be refused while the wall clock is not set. When restored after a restart, a temporary limit above the permanent limit SHALL be dropped (a wrong wall clock could otherwise extend it); a lower one SHALL apply as the lower of the permanent and temporary limits until a plausible wall clock (not earlier than the time the limit was set) is known, then until its end time. It SHALL never be extended.

#### Scenario: Temporary limit without a clock
- **WHEN** the wall clock is not set and the user sets a temporary limit of 10000 mA for 3600 s
- **THEN** the command is refused with reason "clock not set"

#### Scenario: Restored before the clock is set
- **WHEN** Nova restarts with a permanent limit of 32000 mA and a temporary limit of 10000 mA ending at 1798761600 s, and no wall clock yet
- **THEN** the user limit is 10000 mA

#### Scenario: Boost not restored after a restart
- **WHEN** Nova restarts with a permanent limit of 16000 mA and a temporary limit of 32000 mA that has not ended, and the wall clock is then set
- **THEN** the user limit stays 16000 mA, the temporary limit is dropped, and the settings revision is incremented

#### Scenario: Clock set after the end time
- **WHEN** a restored temporary limit ends at 1798761600 s and the wall clock is then set to 1798765200 s
- **THEN** the permanent limit applies and the settings change without temporary limit is reported

#### Scenario: Clock earlier than the set time
- **WHEN** a restored temporary limit of 10000 mA was set at 1798758000 s, the permanent limit is 32000 mA, and the wall clock is set to 1767225600 s
- **THEN** the user limit stays 10000 mA and the temporary limit is kept

### Requirement: User settings boundary
Nova SHALL start from given user settings (mode, permanent limit, temporary limit) and SHALL expose them in the state with a revision number incremented on every change, including the end of a temporary limit, so they can be persisted from the state without relying on events. A restored limit outside 6000 mA to the installer maximum SHALL be clamped into that range with a warning.

#### Scenario: Restored mode Off
- **WHEN** Nova starts with mode Off while the controller charges
- **THEN** `$FS` is the first control frame after the resync and no `$FE` is sent

#### Scenario: Restored limit above the installer maximum
- **WHEN** Nova starts with a permanent limit of 40000 mA and an installer maximum of 32000 mA
- **THEN** the permanent limit is 32000 mA, the settings revision is incremented, and a "settings clamped" warning is emitted

#### Scenario: Settings change survives event overflow
- **WHEN** the user lowers the permanent limit to 10000 mA and 40 more events are emitted before any is drained
- **THEN** the state shows the permanent limit 10000 mA with a settings revision one higher than before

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
For any sequence of controller bytes, ticks, commands and clock settings, Nova SHALL NOT panic and SHALL use bounded memory. It SHALL NOT send `$SC n V` with n × 1000 above the latest permitted current, and SHALL NOT send `$FE`, nor an `$SB` that ends a pause (external stop, Nova pause or user pause held), while the mode is Off, an external stop is latched, or without a resume decision. Releasing the boot lock with no pause held is not a resume.

#### Scenario: Arbitrary control sequences
- **WHEN** random byte streams, ticks, commands, wall-clock settings and controller behaviours are applied
- **THEN** every invariant holds against the fake controller's own record of who stopped it, and no evaluation panics

### Requirement: A resume cancelled without a final answer keeps the external stop
A resume decision that ended an external stop and is cancelled (closing gate, mode Off, pause) before its `$FE` got a final answer (`$OK` or `$NK`) SHALL leave the external stop latched, whether or not that `$FE` was sent. A later active state reading SHALL still end it.

#### Scenario: Resume cancelled after its `$FE` got no answer
- **WHEN** the controller went to sleep by itself, the user sends resume with every gate open, the `$FE` is sent and gets no reply (timeout) or a bare `$NK`, and a gate closes before `$FE` is sent again, then Nova's `$FS` is accepted with the controller still in state 0xFE
- **THEN** the status is "paused externally" at the latest from the next state reading (0xFE), and once the gate reopens no `$FE` is sent, even after the resume dwell, until a new resume decision

#### Scenario: Lost `$FE` that did wake the controller
- **WHEN** the user resumed an external stop, the controller woke on the `$FE` but its reply was lost, and a gate closes before Nova reads the new state
- **THEN** the next state reading (0x03) ends the external stop, and Nova's `$FS` for the gate is Nova's pause, resumed after the dwell once the gate reopens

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
