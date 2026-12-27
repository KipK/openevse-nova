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
`$SC <n>`, `$SL 1` and `$SL 2` SHALL be sent only while the heartbeat is verified. `$SL 1` and `$SL 2` SHALL be sent only if the state read for the command is 0xFE, without the vehicle flag and with the boot lock released. Otherwise the command SHALL end as refused and nothing SHALL be written.

#### Scenario: Service level while ready
- **WHEN** `$SL 2` is submitted with a live grant and the state read is 0x01
- **THEN** `$SL 2` is never sent

#### Scenario: Asleep with the boot lock
- **WHEN** `$SL 2` is submitted with a live grant and the state read is 0xFE with the boot lock shown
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
While the boot lock is shown, `$FF L 0` SHALL be sent only if the state read for it is 0xFE without the vehicle flag. The link SHALL NOT take the change, or the lock still shown after it, for a controller reboot, and SHALL send `$SB` and `$FE` only by their usual rules.

#### Scenario: Turned off while asleep
- **WHEN** Nova is in Off and `$FF L 0` is answered in state 0xFE with the boot lock shown
- **THEN** no reboot is reported, and neither `$SB` nor `$FE` is sent

#### Scenario: Waiting awake
- **WHEN** `$FF L 0` is submitted with a live grant and the state read is 0x00 with the boot lock shown
- **THEN** `$FF L 0` is never sent

### Requirement: Calibration is read outside the resync
Nova SHALL read the current sensor calibration with `$GA` once after each sync and then every 300 s, as it reads the fault counters, never as a step of the resync. A refused or unanswered `$GA` SHALL NOT be sent again before the next period, and SHALL affect neither the sync nor the charge.

#### Scenario: Refused
- **WHEN** the controller answers `$GA` with `$NK`
- **THEN** the link stays synced, the target is applied as before and the calibration is not known

#### Scenario: Never answered
- **WHEN** the controller never answers `$GA` and answers everything else
- **THEN** the link does not go down, and `$GA` is sent once per period

## MODIFIED Requirements

### Requirement: Commands of the installer path
The installer path SHALL carry only `$FF P 0`, `$FF P 1`, `$SC <n>`, `$SC <n> M`, `$SL 1`, `$SL 2`, `$SA <scale> <offset>`, `$S0 0`, `$S0 1`, `$FC`, and `$FF <letter> <0|1>` for a safety check (`D`, `V`, `G`, `R`, `F`, `T`, `O`) or the boot lock (`L`). Any other installer command SHALL be refused when it is submitted: in particular `$SL A`, `$FO`, `$SY 165`, `$Z0` and `$FF E`.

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
