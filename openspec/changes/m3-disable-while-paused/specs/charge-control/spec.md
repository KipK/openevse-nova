## MODIFIED Requirements

### Requirement: Charge status comes from fresh observations
Nova SHALL report a charge status (unknown, disconnected, connected, charging, paused by Nova with its cause: mode Off, user pause, gate, minimum off time or resuming; paused externally; disabled; fault) from the latest controller observations. It SHALL be unknown before the first completed resync, while the link is down, or when the state reading is too old, and paused in state 0xFF from `vehicle-wake`. Each measured value SHALL carry its observation time and a stale flag.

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

### Requirement: Never above the permitted current
Every run target SHALL be the resolver's controller target for the latest inputs or, during the short charge of `vehicle-wake`, the lower of it and 8 A. Nova SHALL NOT ask the controller for a current above the permitted current, including across resyncs, controller reboots and commands. The one exception is `$SC 6 V`, the lowest value, when a pause follows or is in force.

#### Scenario: Cable cap below the user limit
- **WHEN** the user limit is 32000 mA and the cable cap 20000 mA
- **THEN** every `$SC n V` sent has n ≤ 20

#### Scenario: Load shedding cap falls in the turn of a controller reboot
- **WHEN** Nova charges at 32 A, and the load shedding cap falls to 20 A in the turn that learns of a controller reboot
- **THEN** no `$SC n V` sent from that turn on has n > 20 while the cap lasts

### Requirement: Explicit pause and resume commands
A pause command in any mode but Off SHALL pause at once until a resume and SHALL NOT be persisted. A resume command SHALL be refused while the mode is Off, any gate is closed (listed in the reason; exceptions: a wait for the sun or the schedule, a reached session limit) or the state is 0xFF, not from `vehicle-wake`. An accepted resume SHALL end a user pause or an external stop and request an immediate resume, cancelled by a closing gate, a new external stop, a pause or mode Off.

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

## ADDED Requirements

### Requirement: Leaving mode Off is a resume
A mode change from Off to another mode accepted with every other gate open, on a controller not reported disabled, SHALL count as a resume decision that also ends an external stop; with a gate closed other than for lack of sun or for the schedule it SHALL end only a user pause. No other mode change SHALL end a pause, except as "Choosing mode Solar or Scheduled ends a user pause" says. Nova SHALL NOT change the persisted mode itself. A resume decision cancelled before its `$FE` (not one that waits for the sun or the schedule) SHALL leave the external stop latched.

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

#### Scenario: Solar after Off with another gate closed
- **WHEN** the status is "paused externally", mode Off is set, and mode Solar is set while the state reading is stale
- **THEN** no `$FE` is sent, also when the reading is fresh and the sun comes back, and the status stays "paused externally" until a resume

### Requirement: Choosing mode Solar or Scheduled ends a user pause
A change to mode Solar or Scheduled from another mode SHALL end a user pause: the sun or the schedule decides from there, and Nova's own pause ends by its usual rules. It SHALL NOT end an external stop. Neither the same mode set again nor a change to mode Normal SHALL end a pause.

#### Scenario: Normal to Solar keeps an external stop
- **WHEN** an external stop is in force in mode Normal and the user sets mode Solar, then mode Normal
- **THEN** the stop stays and no `$FE` is sent

#### Scenario: Normal to Scheduled keeps an external stop
- **WHEN** an external stop is in force in mode Normal and the user sets mode Scheduled during a slot
- **THEN** the stop stays and no `$FE` is sent

#### Scenario: Scheduled ends a user pause
- **WHEN** a user pause is in force in mode Normal or Solar and the user sets mode Scheduled
- **THEN** the charge starts during a slot once the minimum off time has passed; outside the slots the status is a pause by Nova and `$FE` is sent at the next slot

#### Scenario: Solar ends a user pause
- **WHEN** a user pause is in force in mode Normal and the user sets mode Solar
- **THEN** exactly one `$FE` is sent once the surplus is steady; without sun the status is a pause by Nova until then

#### Scenario: Same mode again, or Normal
- **WHEN** a user pause is in force in mode Solar or Scheduled and the same mode is set again, or mode Normal
- **THEN** the pause stays and no `$FE` is sent

## REMOVED Requirements

### Requirement: Off then Normal is a resume
**Reason**: Choosing mode Solar or Scheduled now ends a user pause (owner, 2026-12-29).
**Migration**: "Leaving mode Off is a resume" keeps its rules and scenarios; "Choosing mode Solar or Scheduled ends a user pause" is new.
