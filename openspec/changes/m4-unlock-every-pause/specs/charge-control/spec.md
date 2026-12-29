## REMOVED Requirements

### Requirement: The boot lock does not outlast a wait
**Reason**: the lock is released during every pause that Nova controls, no longer only during a wait.
**Migration**: replaced by "The boot lock does not outlast a pause" and "What keeps the boot lock during a pause". No data or API changes.

## MODIFIED Requirements

### Requirement: Nova resumes only what it paused or the user resumes
Nova SHALL end a pause (by `$FE`, or by an `$SB` that ends the pause) only in a mode other than Off with every gate open and no user pause, and either after an accepted resume, badge start, Boost or mode change from Off, or, with no external stop, when Nova paused it itself and every gate has stayed open for the resume dwell (default 30000 ms) since they last reopened. Pausing SHALL never wait.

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

### Requirement: External stops are respected
A transition into sleeping (0xFE) SHALL latch an external stop unless the latest `$FS` of this controller boot is pending, or is unconfirmed or accepted with no state other than 0xFE read since (design D5). A first 0xFE reading with no known previous state (start without a hint, lost reboot) SHALL latch one regardless. It SHALL be reported as "paused externally"; Nova SHALL NOT resume it, nor send an `$SB` that ends it, until a resume decision. A reboot SHALL NOT clear it; a later active state SHALL.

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
- **THEN** the first state reading (0xFE, no known previous state) latches an external stop: no `$FE` and no `$SB` that ends the pause are sent while the mode stays Off, and setting mode Normal (leaving Off) then sends exactly one `$FE`

#### Scenario: Button sleep after a seen button wake under the boot lock
- **WHEN** Nova paused a boot-locked controller with an accepted `$FS` for mode Off, a press wakes it into 0x00 and Nova reads 0x00, then a second press sleeps it again
- **THEN** the stop is latched as external: no `$SB` that ends the pause and no `$FE` are sent while the mode stays Off, and setting mode Normal (leaving Off) then releases the lock if it is still shown and sends one `$FE`

#### Scenario: Held after a controller reboot
- **WHEN** an external stop is latched and the controller reboots into state 0x00 with the boot lock enabled
- **THEN** the status is "paused externally", not "unknown"

#### Scenario: Sleeping controller at Nova start
- **WHEN** Nova starts in mode Normal without a hand-over hint and the resync finds the controller in state 0xFE
- **THEN** the status is "paused externally" and no `$FE` is sent

#### Scenario: Local stop survives a link flap
- **WHEN** the controller was stopped locally, then the link goes down and recovers with a new sync generation
- **THEN** no `$FE` is sent after the resync

#### Scenario: Gate blip does not undo a local stop
- **WHEN** the controller was stopped locally, then the state reading goes stale (fault gate closed) and is fresh again 5000 ms later
- **THEN** no `$FE` is sent, even after the resume dwell

#### Scenario: Controller reboot keeps a local stop
- **WHEN** the controller was stopped locally, then reboots with the boot lock enabled and reports state 0x00
- **THEN** `$SC n V` may be sent but no `$SB` that ends the pause and no `$FE` are sent until a resume decision

#### Scenario: Local resume ends the stop
- **WHEN** the controller was stopped locally and then reports state 0x03 on its own
- **THEN** the status is "charging" and a later local stop is again respected

### Requirement: A sleep reported while the link is down is external
From the moment the link goes down until it is synced again or a controller reboot is handled, an `$AT FE` SHALL latch an external stop, and a pending resume SHALL have no effect. Exception (design D5): when Nova's `$FS` was still unsettled at the drop (pending, or unconfirmed with no state other than 0xFE read since), that `$AT` is Nova's, unless it shows the boot-lock flag 0x4000 again after the lock was seen released.

#### Scenario: Sleep reported while the link is down
- **WHEN** the controller was stopped locally, a resume is accepted while the line is cut, the link goes down, the controller reboots unseen into its boot lock, a press sleeps it and its `$AT FE` reaches Nova while the link is down, then the controller reboots unseen again into 0x00
- **THEN** an external stop is latched and the resume has no effect: after the resync no `$SB` that ends the pause and no `$FE` are sent until a new resume decision; without that `$AT FE` the outcome is the same, because the gate the cut closed cancelled the resume before its lost `$FE` got an answer (requirement "A resume cancelled without a final answer keeps the external stop")

#### Scenario: Own pause reported while the link is down
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line and the link goes down, then the controller's `$AT FE` arrives while the link is still down
- **THEN** the sleep is attributed to Nova: after the resync the status is "paused by Nova (mode Off)" and setting mode Normal sends `$FE`

#### Scenario: Own pause lost, then a reboot into the boot lock
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line, the controller sleeps by itself, reboots unseen into its boot lock, and a press sleeps it with an `$AT FE` showing the flag 0x4000 while the link is down
- **THEN** the sleep is external: no `$SB` that ends the pause and no `$FE` are sent until a resume decision

#### Scenario: Local stop during the resync after a cut
- **WHEN** Nova holds the controller paused for a closed gate, the link goes down, a local wake is lost on the cut line, the probe is answered, and the controller is stopped locally before the resync ends, its `$AT FE` received
- **THEN** an external stop is latched: once the gate is open no `$FE` is sent until a resume decision, and the status is "paused externally"

#### Scenario: Reboot handled during the resync after a cut
- **WHEN** mode Off holds the controller paused, the link goes down, and `$AT 00` then `$AB` arrive during the resync that follows, so that Nova's `$FS` is sent again and answered by `$OK` and an `$AT FE`
- **THEN** the pause is Nova's: the status is "paused by Nova (mode Off)"

#### Scenario: Own pause reported during the resync after a cut
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line, the link goes down, the probe is answered, and the controller's `$AT FE` arrives before the resync ends
- **THEN** the sleep is attributed to Nova, as while the link is down

#### Scenario: Link flap over a pause of Nova
- **WHEN** Nova holds the controller paused for a closed gate, the link goes down and the resync ends with a `$GS` in state 0xFE, no `$AT` received
- **THEN** the pause stays Nova's, and `$FE` is sent once the gate is open and the dwell is over

### Requirement: Leaving mode Off is a resume
A mode change from Off to another mode accepted with every other gate open, on a controller not reported disabled, SHALL count as a resume decision that also ends an external stop; with a gate closed other than for lack of sun or for the schedule it SHALL end only a user pause. Nova SHALL NOT change the persisted mode itself. A resume decision cancelled before its `$FE` (not one that waits for the sun or the schedule) SHALL leave the external stop latched.

#### Scenario: Normal after Off resumes an external stop
- **WHEN** the status is "paused externally" because Nova started with the controller asleep, and the user sets mode Off then mode Normal more than 30000 ms after the off time started, with every gate open
- **THEN** exactly one `$FE` is sent and the status becomes "charging" once the controller reports state 0x03

#### Scenario: Normal without Off keeps an external stop
- **WHEN** the status is "paused externally" in mode Normal and the user sets mode Normal again
- **THEN** no `$FE` and no `$SB` that ends the pause are sent and the status stays "paused externally"

#### Scenario: Normal after Off with a closed gate keeps an external stop
- **WHEN** the status is "paused externally", mode Off is set, and mode Normal is set while the state reading is stale
- **THEN** no `$FE` is sent, and none and no `$SB` that ends the pause once the reading is fresh again, nor after a controller reboot into its boot lock

#### Scenario: Normal after Off on a disabled controller resumes nothing
- **WHEN** the status is "paused externally", mode Off is set, the controller reports state 0xFF, and mode Normal is set
- **THEN** no `$FE` and no `$SB` that ends the pause are sent, and the stop still holds after a controller reboot

#### Scenario: Deferred resume cancelled by a gate keeps the external stop
- **WHEN** the status is "paused externally", mode Off then mode Normal are set inside the minimum off time, and a gate closes before the deferred `$FE` is sent, then reopens
- **THEN** the status stays "paused externally", no `$FE` and no `$SB` that ends the pause are sent, also after a controller reboot into its boot lock, and a later Off then Normal sends exactly one `$FE`

#### Scenario: Solar after Off with enough sun
- **WHEN** the status is "paused externally", mode Off is set, and mode Solar is set more than 30000 ms later while the surplus allows 8 A steadily
- **THEN** exactly one `$FE` is sent once 60 s of surplus and the resume dwell have passed, after `$SC` was applied for the solar target

#### Scenario: Solar after Off at night
- **WHEN** the status is "paused externally", mode Off is set, and mode Solar is set at night
- **THEN** no `$FE` is sent in the night, the status is a pause by Nova for lack of sun, and exactly one `$FE` is sent when the surplus is steady

#### Scenario: Solar after Off with another gate closed
- **WHEN** the status is "paused externally", mode Off is set, and mode Solar is set while the state reading is stale
- **THEN** no `$FE` is sent, also when the reading is fresh and the sun comes back, and the status stays "paused externally" until a resume

### Requirement: A pause handed over by the previous run is Nova's
When Nova starts with a hand-over hint, whether after an update, a planned restart, a panic or a watchdog reset, a first state observation received with the link up that shows the controller sleeping and its boot lock released SHALL be Nova's own gate pause; with the lock shown or unknown it SHALL be an external stop. Nova's pause SHALL end only by the resume rules: after the minimum off time from Nova's start and the resume dwell with every gate open.

#### Scenario: Sleeping controller after an update hand-over
- **WHEN** Nova starts with the hint in mode Normal and the resync finds the controller in state 0xFE with a vehicle connected
- **THEN** the status is "paused by Nova", no `$FE` is sent before 30000 ms after Nova's start or before the dwell, then one `$FE` is sent

#### Scenario: Sleeping controller without a hand-over
- **WHEN** Nova starts without the hint and the resync finds the controller in state 0xFE
- **THEN** the status is "paused externally" and no `$FE` is sent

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
- **THEN** the status is "paused externally", and neither `$FE` nor an `$SB` that ends the pause is sent until a resume

## ADDED Requirements

### Requirement: The boot lock does not outlast a pause
When Nova pauses a controller that shows its boot lock, whatever the pause, Nova SHALL ask for the release of the lock while the controller sleeps, once the minimum off time has passed. The release SHALL end no pause: an external stop, a user pause and Off SHALL stay, and `$FE` SHALL follow only by the resume rules. Exceptions: "What keeps the boot lock during a pause". Any other `$SB` is one "that ends the pause".

#### Scenario: Controller then Nova restarted
- **WHEN** the mode is Off, the controller restarts, Nova restarts, and the user then chooses Normal with a badge required and no vehicle
- **THEN** `$FS`, then `$SB` are sent once the minimum off time has passed, no `$FE` is sent, and the status stays "paused externally"

#### Scenario: User pause, then both restarted
- **WHEN** the mode is Normal with every gate open, the user pauses, the controller restarts, then Nova
- **THEN** the status is "paused externally", `$FS`, then `$SB` are sent once the minimum off time has passed, and only a resume sends `$FE`

#### Scenario: Controller restarted during an external stop
- **WHEN** an external stop is latched with every gate open, and the controller alone restarts into state 0x00 with its boot lock
- **THEN** `$FS`, then `$SB` are sent, the status stays "paused externally", and the vehicle is reported connected or not

#### Scenario: External stop under the lock
- **WHEN** an external stop is latched on a controller that shows its boot lock, with a gate closed or none
- **THEN** `$SB` is sent once 0xFE is read after an accepted `$FS`, the status stays "paused externally", and only a resume decision sends `$FE`

#### Scenario: Off or user pause under the lock
- **WHEN** the controller reboots into its boot lock in mode Off, or during a user pause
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
During a pause Nova SHALL keep the boot lock while the controller reports a fault or its state is not fresh, the heartbeat is not available, the controller is not supported, the installer record is unreadable, a firmware update holds the charge, the controller has a button that Nova does not own, or its delay timer is enabled.

#### Scenario: Gate that keeps the lock
- **WHEN** a session limit is reached and the installer record is unreadable, a firmware update holds the charge, or the fault reading is stale
- **THEN** no `$SB` is sent while that gate is closed, and it is sent once the gate is open

#### Scenario: Delay timer enabled on the controller
- **WHEN** power returns with a session limit reached, and the controller boots in 0x00 with its lock and its delay timer enabled, inside its time window
- **THEN** `$FS` is sent, no `$SB` is sent, the controller stays asleep, and a resume starts the charge

#### Scenario: Button present and not owned during a pause
- **WHEN** the controller has a button that Nova does not own, and power returns in mode Scheduled before a slot
- **THEN** no `$SB` is sent before the resume
