# Spec Delta

## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: Explicit pause and resume commands
A pause command in any mode but Off SHALL pause at once until a resume and SHALL NOT be persisted. A resume command SHALL be refused while the mode is Off, any gate is closed (listed in the reason; exceptions: a wait for the sun or the schedule, a reached session limit) or the controller is disabled. An accepted resume SHALL end a user pause or an external stop and request an immediate resume, cancelled by a closing gate, a new external stop, a pause or mode Off.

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

#### Scenario: Resume with only the session limit reached
- **WHEN** the only closed gate is "session limit reached", the minimum off time has passed, and the user sends resume
- **THEN** the command is accepted and the session limit ends

### Requirement: Nova owns the controller button
After each resync, when the controller settings show its button enabled, Nova SHALL request once the read-verified `$FF B 0`, so presses arrive as `$AN`. In any mode but Off a short press SHALL pause in states 0x02/0x03 and act as a resume in any paused or held state (exception: "A resume that waits for the sun can be undone in place"); otherwise (state 0x01, a fault, 0x00 not held), in mode Off, and for a long press it SHALL only be reported.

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
- **WHEN** the button is not owned, the user paused with a pause command whose `$FS` was accepted in this controller boot, Nova read state 0xFE after that command, and a local press makes the controller report state 0x03
- **THEN** the user pause ends and no `$FS` is sent again

#### Scenario: Controller wake does not end a user pause
- **WHEN** the button is owned, the user paused with a pause command, and the controller reports state 0x03 on its own (delay timer)
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

#### Scenario: Short press during a fault
- **WHEN** the controller is in fault state 0x06 and `$AN 0` arrives
- **THEN** no control frame is sent and the press is reported

### Requirement: Nova resumes only what it paused or the user resumes
Nova SHALL end a pause (by `$FE`, or by releasing the boot lock while a pause is held) only in a mode other than Off with every gate open and no user pause, and either after an accepted resume, Boost or mode change from Off, or, with no external stop, when Nova paused it itself and every gate has stayed open for the resume dwell (default 30000 ms) since they last reopened. Pausing SHALL never wait.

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
A mode change from Off to another mode accepted with every other gate open, on a controller not reported disabled, SHALL count as a resume decision that also ends an external stop; with a gate closed other than for lack of sun or for the schedule it SHALL end only a user pause. No other mode change SHALL end a pause. Nova SHALL NOT change the persisted mode itself. A resume decision cancelled before its `$FE` (not one that waits for the sun or the schedule) SHALL leave the external stop latched.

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

#### Scenario: Solar after Off with enough sun
- **WHEN** the status is "paused externally", mode Off is set, and mode Solar is set more than 30000 ms later while the surplus allows 8 A steadily
- **THEN** exactly one `$FE` is sent once 60 s of surplus and the resume dwell have passed, after `$SC` was applied for the solar target

#### Scenario: Solar after Off at night
- **WHEN** the status is "paused externally", mode Off is set, and mode Solar is set at night
- **THEN** no `$FE` is sent in the night, the status is a pause by Nova for lack of sun, and exactly one `$FE` is sent when the surplus is steady

#### Scenario: Normal to Solar keeps every pause
- **WHEN** a user pause or an external stop is in force in mode Normal and the user sets mode Solar, then mode Normal
- **THEN** the pause stays and no `$FE` is sent

#### Scenario: Solar after Off with another gate closed
- **WHEN** the status is "paused externally", mode Off is set, and mode Solar is set while the state reading is stale
- **THEN** no `$FE` is sent, also when the reading is fresh and the sun comes back, and the status stays "paused externally" until a resume

#### Scenario: Normal to Scheduled keeps every pause
- **WHEN** a user pause or an external stop is in force in mode Normal and the user sets mode Scheduled during a slot
- **THEN** the pause stays and no `$FE` is sent

### Requirement: Pause ownership survives a link cut
A link cut alone SHALL NOT change who paused the controller. Each resume decision SHALL send at most one `$FE` that gets a final answer; a controller still sleeping after it is then a stop only a new resume decision ends (a resume command, a short press, a Boost, or a mode change from Off).

#### Scenario: Nova pause survives a link flap
- **WHEN** Nova paused the controller for mode Off, the link goes down and resyncs, and the user sets mode Normal after the minimum off time
- **THEN** the status after the resync is "paused by Nova (mode Off)", and `$FE` is sent when mode Normal is accepted

#### Scenario: One resume per decision
- **WHEN** Nova resumes its own pause after the dwell and the controller answers `$FE` with `$OK` (or `$NK`) but stays in state 0xFE
- **THEN** exactly one `$FE` is sent, the status becomes "paused externally", and a later resume command sends one more `$FE`

### Requirement: Minimum off time before a resume
Nova SHALL NOT send `$FE`, nor release the boot lock while a pause is held, within 30000 ms of the start of the off time, whatever the path (command, button, Boost, mode change, slot start, automatic resume). A resume command inside that time SHALL be refused with the remaining seconds; a mode change from Off and a Boost SHALL be accepted and their resume deferred. Pausing SHALL never wait.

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

### Requirement: The boot lock does not outlast a wait
When Nova pauses a controller that shows its boot lock, and the only closed gates are a reached session limit or a wait for the sun or the schedule, with no user pause and no external stop, Nova SHALL ask for the release of the lock while the controller sleeps, once the minimum off time has passed. A controller whose delay timer is enabled SHALL keep its lock. This SHALL NOT be the end of the pause nor a start: `$FE` SHALL follow only by the resume rules. In every other case the lock SHALL stay.

#### Scenario: Power cut with a limit reached
- **WHEN** power returns with a session limit reached, and the controller starts in state 0x00 with its boot lock
- **THEN** `$FS` is sent, then `$SB` once state 0xFE is read and the minimum off time has passed, no `$FE` is sent, and the vehicle is reported connected or not

#### Scenario: Any other gate
- **WHEN** a session limit is reached and the installer record is unreadable, a firmware update holds the charge, the fault reading is stale, or load shedding allows less than 6000 mA
- **THEN** no `$SB` is sent while that gate is closed

#### Scenario: Delay timer enabled on the controller
- **WHEN** power returns with a session limit reached, and the controller boots in 0x00 with its lock and its delay timer enabled, inside its time window
- **THEN** `$FS` is sent, no `$SB` is sent, the controller stays asleep, and a resume starts the charge

#### Scenario: External stop under the lock
- **WHEN** an external stop is latched on a controller that shows its boot lock
- **THEN** no `$SB` is sent until a resume decision

#### Scenario: Controller that wakes after the release
- **WHEN** the lock was released during a wait and the controller reports state 0x02 or 0x03 on its own
- **THEN** `$FS` is sent again within 1000 ms

#### Scenario: Second press after the release
- **WHEN** a short press ended a user pause at night in mode Solar on a locked controller, the lock is then released, and a second press follows
- **THEN** the status is a user pause, as without the release, and the morning sun starts nothing

#### Scenario: Power cut before a slot
- **WHEN** power returns at 14:00 in mode Scheduled with a slot at 22:00, and the controller starts with its boot lock
- **THEN** `$FS`, then `$SB` are sent, no `$FE` is sent before 22:00, and an unplug in the afternoon is seen

### Requirement: Pause cause is reported
A controller held only by the minimum off time SHALL be reported as paused by Nova for that cause, with the time the hold ends. From an accepted `$FE` until the next state reading, a sleeping controller SHALL be reported as paused by Nova (resuming). A sleeping controller that Nova neither paused nor is resuming SHALL be reported as paused externally, since only a resume decision ends it.

#### Scenario: Power restore with the boot lock
- **WHEN** Nova and the controller start together, the controller in state 0x00 with its boot lock, every gate open
- **THEN** the status is "paused by Nova (minimum off time)" with a resume time 30000 ms after Nova's start, and `$SB` is sent at that time, not before

#### Scenario: Cancelled resume leaves an external stop
- **WHEN** the user resumed an external stop and a closing gate, other than a wait for the sun or the schedule, cancelled the resume before `$FE` was sent
- **THEN** once the gate reopens the status is "paused externally" with no resume time, and no `$FE` is sent

#### Scenario: Resume accepted before the state report
- **WHEN** Nova resumes its pause and `$FE` is answered `$OK` before any `$AT` or `$GS` reply shows the new state
- **THEN** the status is "paused by Nova (resuming)" until the next state reading, which decides between "charging" and "paused externally"

#### Scenario: Resume that waits for the sun
- **WHEN** the user resumed an external stop in mode Solar and the solar cap alone closed the gate before `$FE` was sent
- **THEN** the status is "paused by Nova (gate)", not "paused externally", and one `$FE` is sent when the surplus is steady

### Requirement: A resume cancelled without a final answer keeps the external stop
A resume decision that ended an external stop and is cancelled (closing gate, mode Off, pause) before its `$FE` got a final answer (`$OK` or `$NK`) SHALL leave the external stop latched, whether or not that `$FE` was sent. A resume that waits for the sun or the schedule is not cancelled. A later active state reading SHALL still end it.

#### Scenario: Resume cancelled after its `$FE` got no answer
- **WHEN** the controller went to sleep by itself, the user sends resume with every gate open, the `$FE` is sent and gets no reply (timeout) or a bare `$NK`, and a gate closes before `$FE` is sent again, then Nova's `$FS` is accepted with the controller still in state 0xFE
- **THEN** the status is "paused externally" at the latest from the next state reading (0xFE), and once the gate reopens no `$FE` is sent, even after the resume dwell, until a new resume decision

#### Scenario: Lost `$FE` that did wake the controller
- **WHEN** the user resumed an external stop, the controller woke on the `$FE` but its reply was lost, and a gate closes before Nova reads the new state
- **THEN** the next state reading (0x03) ends the external stop, and Nova's `$FS` for the gate is Nova's pause, resumed after the dwell once the gate reopens

#### Scenario: Cloud after an unanswered `$FE`
- **WHEN** a resume of an external stop is accepted in mode Solar, its `$FE` is sent and not answered, and the surplus is lost
- **THEN** the solar cap is 6000 mA and the gate stays open until the outcome is read, 15000 ms at most, so the resume is not cancelled

### Requirement: A resume in mode Solar waits for the sun
While the solar cap alone closes the gate (only "below minimum current" is closed, every other cap is at least 6000 mA, and the solar option is on), Nova SHALL accept a resume command, a short press and a change from Off to Solar as with every gate open. An accepted one, and one overtaken by a cloud before its `$FE`, SHALL end the user pause and the external stop and become a pause by Nova for this gate, resumed by itself when there is enough sun. Only the schedule gate SHALL be treated so too.

#### Scenario: Resume at night in mode Solar
- **WHEN** the user paused at 17:00 in mode Solar and sends resume at 21:00 with no surplus
- **THEN** the command is accepted, no `$FE` is sent in the night, and the status is a pause by Nova for lack of sun

#### Scenario: Short press at night in mode Solar
- **WHEN** a short press paused the charge and another arrives an hour later with no surplus
- **THEN** the pause of the user ends, no `$FE` is sent, and the charge starts when the surplus is steady

#### Scenario: Cloud before the resume is sent
- **WHEN** a resume that ends an external stop is accepted with enough sun, and the surplus is lost before `$FE` is sent, with `$SC` still pending
- **THEN** no `$FE` is sent, the external stop does not come back, and exactly one `$FE` is sent when the surplus is steady again

#### Scenario: Load shedding too
- **WHEN** the solar cap is 0 mA, the load shedding cap 4000 mA, and the user sends resume
- **THEN** the command is refused and the pause of the user stays

#### Scenario: Another gate closes before the sun
- **WHEN** a resume was accepted at night and the heartbeat is lost for 60 s before the morning
- **THEN** charging still starts by itself in the morning, by the rules of a pause by Nova

#### Scenario: Stop after the resume
- **WHEN** a resume was accepted at night, and the controller is then read awake by its own action and asleep again before any new `$FS` of Nova
- **THEN** the status is "paused externally" and the sun does not resume it

#### Scenario: Another gate closes after `$FE`
- **WHEN** a resume of an external stop is accepted in mode Solar, `$FE` is sent and not answered, and the heartbeat gate closes
- **THEN** the external stop stays latched, as in mode Normal

#### Scenario: Option off
- **WHEN** Nova is in mode Solar with the option off and the user sends resume
- **THEN** the command is refused with the closed gate, and no pause ends

#### Scenario: Pause after the resume
- **WHEN** a resume was accepted at night and the user then sends pause
- **THEN** the morning sun starts nothing

#### Scenario: Nova restarts while waiting
- **WHEN** a resume was accepted at night and Nova restarts before the morning, with no confirmed `$FS` of its own to hand over
- **THEN** the status is "paused externally" and nothing starts without a new resume

## REMOVED Requirements

### Requirement: Temporary limit across a restart
**Reason**: Replaced word for word by "A temporary limit ends at a wall-clock time". Only its vocabulary changes: "boost" named a temporary limit above the permanent one, and now names the request to charge now.
**Migration**: None. The behaviour is the same.
