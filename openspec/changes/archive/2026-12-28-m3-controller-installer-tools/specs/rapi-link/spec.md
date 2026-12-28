## ADDED Requirements

### Requirement: The current is put back right after a write that changes it
After `$SC <n>`, `$SL 1` or `$SL 2`, answered, refused or timed out, the next frame SHALL be `$SC <x> V`, before the resync, and never `$FS`. x SHALL be the lowest of the current of the target (during a pause, the permitted current), the permitted current when the frame leaves, and the last current read before the write. It SHALL be 6 A at least, and 6 A without a fresh target or a current read.

#### Scenario: Persistent maximum
- **WHEN** `$SC 32` is submitted with a live grant, without a vehicle, with a target and a last current read of 16 A
- **THEN** it is sent once, the next frame is `$SC 16 V`, and the resync follows

#### Scenario: Reply to the maximum lost
- **WHEN** `$SC 32` gets no answer, a vehicle is plugged in, and the target and the last current read are 16 A
- **THEN** the frame after `$SC 32` is `$SC 16 V`

#### Scenario: Service level
- **WHEN** `$SL 2` is answered in Off, and the permitted current and the last current read are 16 A
- **THEN** the next frame is `$SC 16 V`

#### Scenario: During a pause
- **WHEN** Nova pauses the charger, the permitted current is 10 A, the last current read 16 A, and `$SC 32` is answered
- **THEN** the next frame is `$SC 10 V`, and neither `$FS` nor `$FE` is sent for it

#### Scenario: Stale target
- **WHEN** the target is stale and `$SC 32` is answered
- **THEN** the next frame is `$SC 6 V`

#### Scenario: Reduced by heat
- **WHEN** the target is 32 A, the controller has reduced its current to 16 A, and `$SC 32` is answered
- **THEN** the next frame is `$SC 16 V`

#### Scenario: Permitted current lowered meanwhile
- **WHEN** the target is 16 A, the permitted current falls to 8 A while `$SC 32` waits for its answer
- **THEN** the next frame is `$SC 8 V`

### Requirement: The current put back is confirmed
Only an answer that gives the current in force SHALL end this step. Any other answer, or none, SHALL count as a failed attempt, and `$SC 6 V` SHALL be sent before any other frame, until the link is down after 3 failed attempts in a row, the write included.

#### Scenario: Two answers lost
- **WHEN** `$SC 32` is answered and the next two frames are not
- **THEN** they are `$SC <x> V` then `$SC 6 V`, and the frame after them is `$SC 6 V`

#### Scenario: No answer at all
- **WHEN** neither `$SC 32` nor the next two frames are answered
- **THEN** the link is down and no pulse is sent

#### Scenario: Refused without a current
- **WHEN** `$SC <x> V` is answered by an `$NK` that gives no current
- **THEN** the next frame is `$SC 6 V`

### Requirement: Conditions of the writes that change the current
`$SC <n>`, `$SL 1` and `$SL 2` SHALL be sent only while the heartbeat is verified. `$SL 1` and `$SL 2` SHALL be sent only if the state read for the command is 0xFE, without the vehicle flag, with the boot lock released and without the delay timer flag 0x1000. Otherwise the command SHALL end as refused and nothing SHALL be written.

#### Scenario: Service level while ready
- **WHEN** `$SL 2` is submitted with a live grant and the state read is 0x01
- **THEN** `$SL 2` is never sent

#### Scenario: Asleep with the boot lock
- **WHEN** `$SL 2` is submitted with a live grant and the state read is 0xFE with the boot lock shown
- **THEN** `$SL 2` is never sent

#### Scenario: Delay timer set
- **WHEN** `$SL 2` is submitted with a live grant and the state read is 0xFE with the flag 0x1000
- **THEN** `$SL 2` is never sent

#### Scenario: Heartbeat not verified
- **WHEN** the controller refused `$SY` and `$SC 32` is submitted with a live grant
- **THEN** `$SC 32` is never sent

#### Scenario: Hardware maximum
- **WHEN** `$SC 40 M` is answered
- **THEN** the next frame is `$GV`, and no `$SC <x> V` is sent for it

### Requirement: A service level change is not a controller reboot
Between `$SL 1` or `$SL 2` and the `$SV` of the resync that follows, the link SHALL send no `$GG`, and SHALL NOT take the default voltage of the controller for a reboot. A `$AB` in that time SHALL still count as a reboot.

#### Scenario: Default voltage
- **WHEN** `$SL 2` is answered
- **THEN** no `$GG` is sent before `$SV`, and no controller reboot is reported

#### Scenario: Real reboot
- **WHEN** `$AB` arrives after `$SL 2` and before `$SV`
- **THEN** a controller reboot is reported and handled

### Requirement: Turning the boot lock on changes nothing until a restart
After `$FF L 1`, the link SHALL report no controller reboot and send no `$SB` until a reading shows the boot lock. From the next controller start on, the rules of the boot lock release SHALL apply.

#### Scenario: Turned on
- **WHEN** `$FF L 1` is answered and the readings still show the lock released
- **THEN** no reboot is reported and no `$SB` is sent

#### Scenario: Next start
- **WHEN** the controller then restarts with its lock shown, and the target is a run that may start
- **THEN** `$SB` is sent once, after the current and the voltage

### Requirement: Turning the boot lock off is not a reboot
While the boot lock is shown, `$FF L 0` SHALL be sent only if the state read for it is 0xFE without the vehicle flag. With the delay timer flag 0x1000, it SHALL NOT be sent. The link SHALL NOT take the change, or the lock still shown after it, for a controller reboot, and SHALL send `$SB` and `$FE` only by their usual rules.

#### Scenario: Turned off while asleep
- **WHEN** Nova is in Off and `$FF L 0` is answered in state 0xFE with the boot lock shown
- **THEN** no reboot is reported, and neither `$SB` nor `$FE` is sent

#### Scenario: Waiting awake
- **WHEN** `$FF L 0` is submitted with a live grant and the state read is 0x00 with the boot lock shown
- **THEN** `$FF L 0` is never sent

#### Scenario: Woken by the delay timer
- **WHEN** `$FF L 0` is submitted with a live grant and the state read is 0xFE with the boot lock and the flag 0x1000
- **THEN** `$FF L 0` is never sent

### Requirement: Calibration is read outside the resync
Nova SHALL read the current sensor calibration with `$GA` once after each sync and then every 300 s, as it reads the fault counters, never as a step of the resync. A refused or unanswered `$GA` SHALL NOT be sent again before the next period, and SHALL affect neither the sync nor the charge.

#### Scenario: Refused
- **WHEN** the controller answers `$GA` with `$NK`
- **THEN** the link stays synced, the target is applied as before and the calibration is not known

#### Scenario: Never answered
- **WHEN** the controller never answers `$GA` and answers everything else
- **THEN** the link does not go down, and `$GA` is sent once per period

### Requirement: The controller restart is an installer command
The link SHALL send `$FR` for an installer command only with an unexpired grant, once, as the frame right after the answers to a `$GE` then a `$GS` sent for it, within 3000 ms of the request, and at least 60 s after the last restart sent this way. It SHALL need neither a verified heartbeat nor a fresh target, and SHALL refuse it while a firmware update or a factory reset holds the charger.

#### Scenario: Heartbeat unavailable
- **WHEN** the heartbeat is unavailable, the controller is in state 0x01 and a restart is asked
- **THEN** `$FR` is sent right after the answer to `$GS`

#### Scenario: Second restart too soon
- **WHEN** a restart was sent 20 s ago and another is asked
- **THEN** it is refused as too soon with 40 s left, and nothing is sent

#### Scenario: Update started meanwhile
- **WHEN** a firmware update takes its hold after the request and before the frame
- **THEN** `$FR` is not sent

#### Scenario: Reading lost
- **WHEN** the `$GE` or the `$GS` of the restart gets no answer
- **THEN** `$FR` is not sent, and the refusal says that the state is not known

### Requirement: The controller is not restarted under a charge or a fault with a vehicle
`$FR` SHALL NOT be sent when that `$GS`, or an `$AT` since, shows state 0x03 or 0x04 or the relay flag 0x0040, nor, with the vehicle flag set, in a fault state or with the flag 0x0002 or 0x0080, nor in a state that Nova does not know. In 0x04 and with the vehicle flag, the refusal SHALL name the vehicle.

#### Scenario: Relay on
- **WHEN** `$GS` answers a sleeping state with the flag 0x0040 set
- **THEN** `$FR` is not sent

#### Scenario: Ground fault with a vehicle
- **WHEN** `$GS` answers 0x06 with the vehicle flag set
- **THEN** `$FR` is not sent, and the refusal names the vehicle

#### Scenario: Fault hidden by a pause
- **WHEN** `$GS` answers 0xFE with the vehicle flag and the flag 0x0080
- **THEN** `$FR` is not sent, and the refusal names the vehicle

#### Scenario: Ventilation asked
- **WHEN** `$GS` answers 0x04
- **THEN** `$FR` is not sent, and the refusal names the vehicle

#### Scenario: Failed start
- **WHEN** `$GS` answers 0x09 without the vehicle flag
- **THEN** `$FR` is sent

#### Scenario: Charge that starts after the reading
- **WHEN** an `$AT` with state 0x03 arrives after the answer to `$GS` and before the frame
- **THEN** `$FR` is not sent

#### Scenario: Overheating without a vehicle
- **WHEN** the controller is in 0x0A without a vehicle and answers once every 5 s, and a restart is asked
- **THEN** the request ends within its time limits, as refused if a reading is missing or the link is not synced, and the installer path is free again

### Requirement: A restart never hides a stuck relay
A stuck relay SHALL count as seen from any `$AB`, `$GS` or `$AT` that reports 0x08 until an `$AB` with another result or a state 0x01 or 0x02. In 0x08 or with a stuck relay seen, `$FR` SHALL be sent only if the `$GE` read for it shows the stuck relay check on. With this check off, 0x00, 0xFE and 0xFF SHALL be accepted only if this run of Nova heard an `$AB` and the flag 0x0002 is clear.

#### Scenario: Check on
- **WHEN** the state is 0x08 without the vehicle flag and the check is on
- **THEN** `$FR` is sent, and the controller tests the relay again

#### Scenario: Check off
- **WHEN** the state is 0x08 and the check is off
- **THEN** `$FR` is not sent, and the refusal names the stuck relay

#### Scenario: Check turned off on the controller's menu
- **WHEN** the last sync showed the check on, somebody turned it off on the controller's display, and the state is 0x08
- **THEN** the `$GE` of the restart shows it off, and `$FR` is not sent

#### Scenario: State overwritten
- **WHEN** the last `$AB` reported 0x08, a later `$FS` makes the state read 0xFE, and the check is off
- **THEN** `$FR` is not sent

#### Scenario: Nova restarted since
- **WHEN** the check is off, Nova restarted after the last `$AB`, and the state reads 0xFE
- **THEN** `$FR` is not sent, and the refusal names the stuck relay

#### Scenario: Nova restarted, charger ready
- **WHEN** the check is off, Nova restarted after the last `$AB`, and the state reads 0x01
- **THEN** `$FR` is sent

#### Scenario: Relay found stuck while running
- **WHEN** the check is off, the last `$AB` reported no fault, and `$GS` answers 0xFE with the flag 0x0002
- **THEN** `$FR` is not sent

### Requirement: The restart ends with the start of the controller
The restart SHALL be done when `$AB` arrives, or a reboot is detected, within 20 s of the frame, also when the start reports a failure. Otherwise its outcome SHALL be unknown. The missing reply to `$FR`, or a link that goes down meanwhile, SHALL NOT end the wait. The reboot SHALL be handled as any other. During the wait, a wake of the controller SHALL be taken for its start, never for the button.

#### Scenario: Slow start
- **WHEN** `$AB` arrives 14 s after `$FR`, after the link went down
- **THEN** the restart is done, and the link resyncs

#### Scenario: Vehicle plugged in, paused
- **WHEN** the controller is restarted while Nova pauses a connected vehicle, and starts without a fault
- **THEN** `$FS` is the first command after `$AB`

#### Scenario: Start not heard
- **WHEN** `$AB` is lost, the boot lock is off, Nova pauses a connected vehicle, and the controller is read awake within 20 s of `$FR`
- **THEN** the pause holds and `$FS` is sent

#### Scenario: Frame lost
- **WHEN** `$FR` is lost and no start is seen for 20 s
- **THEN** the outcome is unknown, `$FR` is not sent again, and control went on meanwhile

### Requirement: Nothing writes over the fault of a failed start
From the `$FR` of the installer to the end of the wait, `$FS`, and the `$FD` of the console, SHALL be sent only on a state whose `$GS` was sent after `$FR` and answered.

#### Scenario: Pause asked during a start that fails
- **WHEN** a pause is asked 2.5 s after `$FR`, the controller keeps the frames that it receives while it starts, and its start reports 0x08 or 0x09
- **THEN** no `$FS` writes over the fault, and Nova shows it

#### Scenario: Console during a start that fails
- **WHEN** `$FS` is typed on the console 1.5 s after `$FR`, its `$GS` is not answered, the start reports state 0x00, then 0x08
- **THEN** no `$FS` writes over the fault

### Requirement: An installer command that cannot be encoded is invalid
An installer command that cannot be encoded SHALL be refused as invalid when it is submitted, never as an expired grant, and nothing SHALL be sent for it, not even a reading.

#### Scenario: Current out of range
- **WHEN** a persistent maximum of 5 A is submitted with a live grant
- **THEN** it ends as invalid, and neither `$GS` nor `$SC 5` is sent

## MODIFIED Requirements

### Requirement: One path carries installer commands
The link SHALL hold at most one installer command, submitted with an unexpired installer grant. It SHALL send it only while synced, within 3000 ms of the request, after every safety command and any feature request in progress, and at most once. The restart of the controller takes the same place by the same rules; only its conditions and its end differ.

#### Scenario: Accepted
- **WHEN** `$FF P 1` is submitted with a live grant on a synced link without a vehicle
- **THEN** a `$GS` is sent, then `$FF P 1` once, and a resync follows

#### Scenario: Grant expired while waiting
- **WHEN** the grant expires before the frame can be sent
- **THEN** the frame is never sent and the command ends as refused

#### Scenario: Controller reboot while waiting
- **WHEN** the controller reboots after the command was submitted and before it was sent
- **THEN** the frame is never sent and the command ends as refused

#### Scenario: Button request in progress
- **WHEN** an installer command is submitted while `$FF B 0` waits for its answer
- **THEN** it is sent only after the button request ended

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets, controller boots and installer commands are applied
- **THEN** each accepted command gives at most one frame, never on a reading that shows a vehicle unless it is a restart that its own conditions accept, and every other link invariant holds

### Requirement: An installer command leaves right after a new state reading
The link SHALL send a `$GS` for the installer command, and the command SHALL be the frame right after its answer. If another frame goes first, `$GS` SHALL be sent again. The command SHALL leave only if this answer, and any `$AT` since, shows state 0x01 or 0xFE without the vehicle flag and with the boot lock released, or a case where the setting itself can block the controller. The service level and the restart have conditions of their own instead.

#### Scenario: Controller start before the write
- **WHEN** `$FF P 0` waits, the last reading allows it, and an `$AT` with state 0x00 arrives
- **THEN** it is a controller start: the command is dropped and nothing is written

#### Scenario: Safety command in between
- **WHEN** a lower current must be sent after the answer to the `$GS` and before `$FF P 1`
- **THEN** the current is sent, then a new `$GS`, then `$FF P 1`

#### Scenario: Plugged in after the reading
- **WHEN** an `$AT` with the vehicle flag arrives after the answer to the `$GS` and before `$FF P 1` is sent
- **THEN** `$FF P 1` is never sent and the command ends as refused

#### Scenario: Boot lock shown
- **WHEN** the answer to the `$GS` is state 0xFE with the boot lock and without the vehicle flag
- **THEN** `$FF P 1` is never sent, and `$FF P 0` would be

#### Scenario: Restart with a vehicle
- **WHEN** the answers to the `$GE` and the `$GS` of a restart show state 0x02 with the vehicle flag and no fault
- **THEN** `$FR` is sent, while `$FF P 1` would not be

### Requirement: The resync after an installer command is not a link cut
As soon as an installer command other than the restart ends, answered, refused or timed out, the link SHALL resync, with no poll in between. It SHALL report neither a link cut nor a controller reboot for it, and SHALL still take a boot lock shown again, or a boot report, as a controller reboot.

#### Scenario: Reply lost
- **WHEN** `$FF P 1` gets no answer within the reply timeout
- **THEN** the next frame is `$GV`

#### Scenario: Vehicle plugged in while asleep
- **WHEN** Nova pauses the charger and `$AT FE` with the vehicle flag arrives during this resync
- **THEN** no stop at the charger is recorded, and the charge starts when Nova ends its pause

#### Scenario: Controller restart during the write
- **WHEN** the boot lock was released, the controller restarts unseen during the write, and the `$GS` of the resync shows the boot lock again
- **THEN** a controller reboot is reported and handled

#### Scenario: Restart without a reply
- **WHEN** `$FR` gets no answer within the reply timeout
- **THEN** no resync starts for it, no failed attempt is counted, and the reboot is reported only when the controller starts

### Requirement: Commands of the installer path
The installer path SHALL carry only `$FF P 0`, `$FF P 1`, `$SC <n>`, `$SC <n> M`, `$SL 1`, `$SL 2`, `$SA <scale> <offset>`, `$S0 0`, `$S0 1`, `$FC`, `$FR`, and `$FF <letter> <0|1>` for a safety check (`D`, `V`, `G`, `R`, `F`, `T`, `O`) or the boot lock (`L`). Any other installer command SHALL be refused when it is submitted: in particular `$SL A`, `$FO`, `$SY 165`, `$Z0` and `$FF E`.

#### Scenario: Command not carried
- **WHEN** the heartbeat acknowledgement is submitted with a live grant
- **THEN** it is refused and `$SY 165` is never sent

#### Scenario: Forbidden command
- **WHEN** any sequence of installer commands is submitted
- **THEN** no frame body is `SL A`, `SY 165` or `Z0`, or starts with `FO` or `FF E`

#### Scenario: Safety check without an installer command
- **WHEN** any sequence of link operations without an installer command is performed
- **THEN** no `$FF` frame for a safety check or the boot lock is sent, in either direction

### Requirement: Feature changes respect the controller variant
Nova SHALL map `$GE` flag bits and `$FF` letters per controller generation, reject without sending a feature the variant's table lacks, and verify every `$FF` with `$GE`. Nova SHALL NOT refuse a feature change because of the controller firmware version: an untested, unrecognised or unparseable version is read with the nearest known table (generation 8 or lower: v8, otherwise v9), with an "untested controller" warning unless the generation is 8 or 9.

#### Scenario: Boot-lock feature on v8.2
- **WHEN** the controller reports `8.2.3.T2` and an installer turns the boot lock on
- **THEN** the command is refused and no `$FF` frame is emitted

#### Scenario: Untested generation accepts a button feature change
- **WHEN** the controller reports `10.0.0` and the core requests the button feature change
- **THEN** an "untested controller" warning is reported, the flags are read with the v9 table, the `$FF` is sent and verified by `$GE`

#### Scenario: Unknown suffix keeps the generation
- **WHEN** the controller reports `9.0.0.weird`
- **THEN** it is read as generation 9 with an unrecognised suffix, without an "untested controller" warning

#### Scenario: Bit 0x0040 on each generation
- **WHEN** `$GE` reports flags `0040`
- **THEN** it is read as auto-start disabled on a v8 controller and as PP auto-ampacity enabled on a v9 controller
