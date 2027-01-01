## MODIFIED Requirements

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

### Requirement: A Nova restart ends no user pause
When the controller stays asleep across a Nova restart, planned or not, and a user pause or mode Off was in force at the restart, Nova SHALL send no `$FE` until a resume decision or a change from Off made after the restart. Exception: a started charge after a dip of the supply (`manual-start`).

#### Scenario: User pause before a restart
- **WHEN** the user pauses the charge during a load shedding stop, Nova restarts, and load shedding then allows 16000 mA
- **THEN** no `$FE` is sent until a resume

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
