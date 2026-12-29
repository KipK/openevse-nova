## MODIFIED Requirements

### Requirement: The boot lock does not outlast a wait
When Nova pauses a controller that shows its boot lock, only for RFID, a reached session limit or a wait for the sun or the schedule, with no user pause, no external stop and a button that Nova owns or that is absent, Nova SHALL ask for the release of the lock while the controller sleeps, once the minimum off time has passed. A controller whose delay timer is enabled SHALL keep its lock. The pause SHALL go on: `$FE` SHALL follow only by the resume rules. In every other case the lock SHALL stay.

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

#### Scenario: Power cut before a slot without a button
- **WHEN** the button is absent, power returns at 14:00 in mode Scheduled with a slot at 22:00, and the controller starts with its boot lock
- **THEN** `$FS`, then `$SB` are sent, and no `$FE` is sent before 22:00

#### Scenario: Button present and not owned during a wait
- **WHEN** the controller has a button that Nova does not own, and power returns in mode Scheduled before a slot
- **THEN** no `$SB` is sent before the resume

#### Scenario: Power returns with RFID required
- **WHEN** Nova pauses a locked controller for RFID alone or alongside a schedule wait, with an absent button and no delay timer
- **THEN** after confirmed sleep and the minimum off time the usual sleeping release allows vehicle detection, with no wake or grant

#### Scenario: A second protection
- **WHEN** RFID and a load shedding stop both hold the locked controller
- **THEN** Nova keeps the boot lock

### Requirement: Explicit pause and resume commands
A pause command in any mode but Off SHALL pause at once until a resume and SHALL NOT be persisted. A resume command SHALL be refused while the mode is Off, any gate is closed (listed in the reason; except a wait for the sun or the schedule, a reached session limit, RFID with remote start on) or the controller is disabled. An accepted resume SHALL end a user pause or an external stop and request an immediate resume, cancelled by a closing gate, a new external stop, a pause or mode Off.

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

### Requirement: Nova resumes only what it paused or the user resumes
Nova SHALL end a pause (by `$FE`, or by releasing the boot lock while a pause is held) only in a mode other than Off with every gate open and no user pause, and either after an accepted resume, badge start, Boost or mode change from Off, or, with no external stop, when Nova paused it itself and every gate has stayed open for the resume dwell (default 30000 ms) since they last reopened. Pausing SHALL never wait.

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

### Requirement: Minimum off time before a resume
Nova SHALL NOT send `$FE`, nor release the boot lock while a pause is held, within 30000 ms of the start of the off time, whatever the path (command, button, badge, Boost, mode change, slot start, automatic resume). A resume command inside that time SHALL be refused with the remaining seconds; a mode change from Off, a badge start and a Boost SHALL be accepted and their resume deferred. Pausing SHALL never wait.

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

### Requirement: A resume cancelled without a final answer keeps the external stop
A resume decision that ended an external stop and is cancelled (closing gate, mode Off, pause) before its `$FE` got a final answer (`$OK` or `$NK`) SHALL leave the external stop latched, whether or not that `$FE` was sent. A resume that waits for the sun or the schedule is not cancelled, nor is a badge start held by a permitted current below 6000 mA. A later active state reading SHALL still end it.

#### Scenario: Resume cancelled after its `$FE` got no answer
- **WHEN** the controller went to sleep by itself, the user sends resume with every gate open, the `$FE` is sent and gets no reply (timeout) or a bare `$NK`, and a gate closes before `$FE` is sent again, then Nova's `$FS` is accepted with the controller still in state 0xFE
- **THEN** the status is "paused externally" at the latest from the next state reading (0xFE), and once the gate reopens no `$FE` is sent, even after the resume dwell, until a new resume decision

#### Scenario: Lost `$FE` that did wake the controller
- **WHEN** the user resumed an external stop, the controller woke on the `$FE` but its reply was lost, and a gate closes before Nova reads the new state
- **THEN** the next state reading (0x03) ends the external stop, and Nova's `$FS` for the gate is Nova's pause, resumed after the dwell once the gate reopens

#### Scenario: Cloud after an unanswered `$FE`
- **WHEN** a resume of an external stop is accepted in mode Solar, its `$FE` is sent and not answered, and the surplus is lost
- **THEN** the solar cap is 6000 mA and the gate stays open until the outcome is read, 15000 ms at most, so the resume is not cancelled

#### Scenario: Load shedding during a badge start
- **WHEN** a badge ends an external stop during the minimum off time and load shedding closes before the `$FE`
- **THEN** the pause is Nova's own, and one `$FE` follows the return of power by the usual resume rules

## ADDED Requirements

### Requirement: Access and Resume are decided together
Nova SHALL apply a badge start or an eligible remote Resume together with any new permission, or refuse both. A badge start SHALL count as an explicit resume decision, including after a user pause or external stop, and SHALL respect the selected mode without starting Boost. Revocation SHALL take effect in the same control turn, including during a start.

#### Scenario: Reached limit
- **WHEN** a limit has been reached in Normal and an eligible badge starts charging again
- **THEN** the reached limit ends and the driver needs no additional command

#### Scenario: Offline start after a pause
- **WHEN** a connected car in Normal is paused by the user or externally, the minimum off time has elapsed, all other conditions allow charging and a valid start tap arrives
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
