# charge-control delta

## RENAMED Requirements

- FROM: `### Requirement: A pause handed over by a firmware update is Nova's`
- TO: `### Requirement: A pause handed over by the previous run is Nova's`

## ADDED Requirements

### Requirement: Only a confirmed gate pause may be handed over
Nova's charging core SHALL offer its pause for a hand-over only while the link is up, a fresh reading shows the controller sleeping with its boot lock released, Nova itself paused it for a closed gate (the dwell after it included), Nova owns the button, and a state reading received after the controller accepted Nova's latest `$FS` showed it sleeping. It SHALL NOT offer it during an external stop, a user pause, mode Off or a pending resume.

#### Scenario: External stop latched before the gate closed
- **WHEN** the controller was stopped locally, a gate then closes, and Nova's `$FS` is accepted by the sleeping controller
- **THEN** the pause is never offered for a hand-over

#### Scenario: Taken-over pause not yet confirmed
- **WHEN** Nova took over a pause from the previous run and the controller has not yet accepted a `$FS` of this run
- **THEN** the pause is not offered for a hand-over

#### Scenario: Second crash before the taken-over pause is confirmed
- **WHEN** a boot took over a pause and the unit panics again before the controller accepted a `$FS` of that boot and a reading followed
- **THEN** the next boot finds no note and reports "paused externally"

#### Scenario: No note for an external stop after a refused resume
- **WHEN** the controller sleeps for an external stop, the controller refuses the user's resume (`$NK`), and a held Nova upload's `$FS` reaches the sleeping controller and the unit restarts before the next state reading
- **THEN** there is no note, and the new image reports the sleeping controller as "paused externally"

#### Scenario: Pause before the boot lock is released
- **WHEN** the controller rebooted, a gate has stayed closed since, and Nova's `$FS` is accepted and confirmed while the readings still show the boot lock
- **THEN** the pause is not offered for a hand-over

### Requirement: A Nova restart ends no stop that is not Nova's
When the controller stays asleep across a Nova restart, planned or not, and a user pause, mode Off or an external stop reported to Nova was in force at the restart, Nova SHALL send no `$FE` until a resume decision made after the restart.

#### Scenario: User pause before a restart
- **WHEN** the user pauses the charge during a load shedding stop, Nova restarts, and load shedding then allows 16000 mA
- **THEN** no `$FE` is sent until a resume

### Requirement: The offer ends with its cause
The offer of a pause for a hand-over SHALL end in the same step as the input that ends one of its conditions, and before a `$FE` of Nova's is written.

#### Scenario: User pause during a gate pause
- **WHEN** the pause is offered during a load shedding stop and a pause command is applied
- **THEN** the offer has ended when the command returns

#### Scenario: Nova resumes
- **WHEN** the pause is offered, every gate has stayed open for the dwell, and Nova takes its `$FE`
- **THEN** the offer has ended before that `$FE` is written

### Requirement: A wake counts as charging until its outcome is seen
A wake SHALL be watched from an accepted or unanswered `$FE` or `$SB`, a fault reading, or a 0x00 reading right after 0xFE, until a reading of 0x01 to 0x03 or 0xFE, or a controller reboot: the relay closes up to 250 ms after a 0x00 reading, and its report can be lost. A `$FS`, a 0x00 reading, or a reading taken while a `$FE` is pending SHALL NOT end the watch.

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
While the button is not under Nova's control, a local press that wakes the controller SHALL end a user pause only if Nova read state 0xFE after it accepted the latest pause command. Otherwise the pause SHALL stay and Nova SHALL pause the controller again.

#### Scenario: Pause after a press whose report was lost
- **WHEN** the button is not owned, the controller sleeps, a local press wakes it and its `$AT 03` is lost, and the user sends pause before the next state reading, which shows 0x03
- **THEN** the user pause stays, `$FS` is sent once after that reading, and no `$FE` is sent

#### Scenario: Pause while a press wakes the controller
- **WHEN** the button is not owned, the controller sleeps, and the user sends pause 100 ms after a local press, while the controller is in state 0x00 and before it reports state 0x03
- **THEN** the user pause stays, `$FS` is sent once after that report, and no `$FE` is sent

#### Scenario: Press before the pause was read back
- **WHEN** the button is not owned, the controller sleeps, the user sends pause, and a local press wakes the controller before Nova reads state 0xFE again
- **THEN** the user pause stays and `$FS` is sent once; a press made after Nova read state 0xFE ends the pause

## MODIFIED Requirements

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
- **WHEN** the button is not owned, the user paused with a pause command whose `$FS` was accepted in this controller boot, Nova read state 0xFE after that command, and a local press makes the controller report state 0x03
- **THEN** the user pause ends and no `$FS` is sent again

#### Scenario: Controller wake does not end a user pause
- **WHEN** the button is owned, the user paused with a pause command, and the controller reports state 0x03 on its own (delay timer)
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

#### Scenario: Short press during a fault
- **WHEN** the controller is in fault state 0x06 and `$AN 0` arrives
- **THEN** no control frame is sent and the press is reported

### Requirement: External stops are respected
A transition into sleeping (0xFE) SHALL latch an external stop unless the latest `$FS` of this controller boot is pending, or is unconfirmed or accepted with no state other than 0xFE read since (design D5). A first 0xFE reading with no known previous state (start without a hint, lost reboot) SHALL latch one regardless. It SHALL be reported as "paused externally"; Nova SHALL NOT resume it nor release the boot lock until a resume decision. A reboot SHALL NOT clear it; a later active state SHALL.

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
- **THEN** `$SC n V` may be sent but no `$SB` and no `$FE` are sent until a resume decision

#### Scenario: Local resume ends the stop
- **WHEN** the controller was stopped locally and then reports state 0x03 on its own
- **THEN** the status is "charging" and a later local stop is again respected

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
- **THEN** the status is "paused externally", and neither `$FE` nor `$SB` is sent until a resume
