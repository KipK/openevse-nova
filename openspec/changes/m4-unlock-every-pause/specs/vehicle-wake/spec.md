## MODIFIED Requirements

### Requirement: The tries are not repeated for the same plug-in
After two tries, with their switch-off or without, Nova SHALL make no other until state 0x03 is read, the unplug is confirmed, or the user ends a pause or a reached limit, starts a Boost, or shows a badge to start. A resume that ends none of these SHALL NOT count. A single reading of 0x01 SHALL NOT count as an unplug. A vehicle that went from state 0x03 to 0x02 without a pause by Nova, outside a short charge, SHALL get none until state 0x03 or an unplug.

#### Scenario: Clouds after a failure
- **WHEN** both tries failed in mode Solar and the sun pauses and resumes the charge five times
- **THEN** no `$FD` is sent

#### Scenario: State 0x01 at each start
- **WHEN** a connected vehicle that never starts reads 0x01 once after every `$FE`, then 0x02
- **THEN** two `$FD` at most are sent

#### Scenario: Vehicle not seen while the controller sleeps
- **WHEN** the vehicle shows in state 0x02 but not in 0xFE, and never starts
- **THEN** the pauses of a try are two at most

#### Scenario: Asked by the user
- **WHEN** both tries failed, the user pauses, then resumes, and the state stays 0x02 for 60 s
- **THEN** a switch-off of 10 s follows

#### Scenario: Resume repeated
- **WHEN** an automation sends Resume every 30 s to a vehicle that never starts
- **THEN** two `$FD` at most are sent

#### Scenario: Charged, then paused again
- **WHEN** a try succeeds, the slot ends, and the next slot finds the vehicle asleep again
- **THEN** two tries are possible again

#### Scenario: Full vehicle
- **WHEN** the vehicle ends its charge itself, the slot ends, and `$FE` at the next slot leaves state 0x02
- **THEN** no `$FD` is sent

### Requirement: A try never passes over a pause
A closed gate, a user pause, mode Off or an update SHALL hold a try as they hold any resume. A try interrupted before its `$FD` SHALL keep its switch-off for the next resume, unless an active state is read first; one interrupted after it SHALL count as used.

#### Scenario: Load shedding during a try
- **WHEN** load shedding closes its gate 10 s after the `$FS` of a try and opens it 300 s later
- **THEN** neither `$FD` nor `$FE` is sent before the gate has been open for the resume dwell, then `$FD` and `$FE` follow

#### Scenario: User pause during a try
- **WHEN** the user pauses 10 s after the `$FS` of a try
- **THEN** no `$FD` and no `$FE` are sent until the user resumes

#### Scenario: Nova restarts during the pause of a try
- **WHEN** Nova restarts between the `$FS` and the `$FD` of a try with every gate open
- **THEN** the status is "paused by Nova (user pause)", nothing is sent by itself, and a resume by the user starts the charge

#### Scenario: Controller restarts during the pause of a try
- **WHEN** the controller restarts, shows state 0x02, and a later pause ends
- **THEN** that resume has no switch-off

### Requirement: A pause during the switch-off is an ordinary pause
While the controller is disabled by Nova and the target is no longer a resume, Nova SHALL send `$FS` and no `$FE`. When the `$FE` of the try had a final answer and left state 0xFF, that sleep SHALL be held as a user pause.

#### Scenario: User pause
- **WHEN** the user pauses 2 s after `$FD`
- **THEN** `$FS` is sent, the controller sleeps, no `$FE` is sent, and the status is a user pause

#### Scenario: Stopped by badge during a switch-off
- **WHEN** the badge that gave the permission is presented 2 s after `$FD`
- **THEN** `$FS` is sent, no `$FE` follows, and the next tap starts the charge

#### Scenario: Update started
- **WHEN** a firmware update takes its hold 2 s after `$FD`
- **THEN** `$FS` is sent, and the update goes on only as with any other pause

#### Scenario: Option turned off
- **WHEN** the option is turned off 2 s after `$FD`
- **THEN** `$FS` is sent, and the charge resumes by the rules of a pause by Nova, without `$FD`

#### Scenario: Resumed again
- **WHEN** the user sends resume 2 s after `$FD`
- **THEN** it is accepted, and `$FE` is sent no earlier than without it

#### Scenario: Start refused in state 0xFF
- **WHEN** the `$FE` of a try is answered `$NK` with its sequence id and the state stays 0xFF
- **THEN** `$FS` is sent, the status is "paused by Nova (user pause)", and no other `$FE` is sent without a resume

### Requirement: A controller found disabled at the start of Nova is put to sleep
With the wake option on, when the first state read after a start of Nova is 0xFF, Nova SHALL hold a user pause and send `$FS`. It SHALL send no `$FE` before a resume decision. With the option off, or in state 0xFF from any other cause, the rules for a disabled controller SHALL apply.

#### Scenario: Crash during the switch-off
- **WHEN** Nova restarts 2 s after its `$FD`, with a hand-over note or not
- **THEN** `$FS` is sent, the status is "paused by Nova (user pause)", and a resume by the user starts the charge

#### Scenario: Slot after the crash
- **WHEN** in the same case a slot starts and the user has done nothing
- **THEN** no `$FE` is sent

#### Scenario: Disabled from the console
- **WHEN** the option is on and an installer sends `$FD` from the debug console
- **THEN** the status is "disabled" and Nova sends neither `$FS` nor `$FE`

### Requirement: An earlier pause puts the short charge off
A user pause from before the plug-in SHALL only put the short charge off: what ends it within the 180 s, a badge for instance but not a change of mode, SHALL still give the short charge.

#### Scenario: Pause from before the plug-in
- **WHEN** a user pause is in force, a badge is required, a vehicle is plugged in before a slot or without sun, and a known badge is presented 9 s later
- **THEN** no `$FE` is sent before the badge, and the short charge starts with it; presented after 180 s, the charge waits

#### Scenario: Pause after the plug-in
- **WHEN** the user pauses 10 s after the plug-in and resumes within the 180 s, before a slot
- **THEN** no `$FE` is sent before the slot

### Requirement: The short charge passes over nothing else
The short charge SHALL NOT start or go on in mode Off, during a user pause, or with any gate closed other than for the sun or the schedule. A Boost, a change of mode, a pause by command or by the button, a stop by badge or an unplug SHALL end it, also while an earlier pause puts it off; the same mode set again SHALL NOT. It SHALL happen once per plug-in. During it the sun does not decide, as during a Boost: the requirements on solar starts SHALL NOT apply.

#### Scenario: Load shedding
- **WHEN** the load shedding cap is 0 mA and a vehicle is plugged in before a slot
- **THEN** no `$FE` is sent unless that cap allows a charge within the 180 s

#### Scenario: Load shedding during the short charge
- **WHEN** the load shedding cap falls to 0 mA after 5 s of the short charge
- **THEN** `$FS` is sent as for any charge

#### Scenario: User pause
- **WHEN** a user pause is in force and a vehicle is plugged in
- **THEN** no `$FE` is sent

#### Scenario: Same mode set again
- **WHEN** mode Scheduled is set again while a pause puts the short charge off, or while it runs
- **THEN** the short charge still starts once the pause ends in time, or goes on

#### Scenario: Badge needed
- **WHEN** a badge is required, a vehicle is plugged in before a slot, and a known badge is presented 60 s later
- **THEN** no `$FE` is sent before the badge, and the short charge starts with it

#### Scenario: Stopped by badge
- **WHEN** the badge is presented during the short charge, then again
- **THEN** `$FS` is sent, and the vehicle waits for its slot

#### Scenario: Any sequence
- **WHEN** any sequence of plug-ins, commands, readings and faults is run with the option on
- **THEN** no `$FE` of a short charge is sent with a gate closed other than for the sun or the schedule

### Requirement: The state tells what the wake does
The state of the charger SHALL tell that Nova is waking the vehicle, from the `$FS` of a try to the next reading of an active state while no gate, mode Off or user pause holds the charge, and that the vehicle did not answer, once the last 60 s have failed, until state 0x03, an unplug, a pause, or the option turned off.

#### Scenario: Given up
- **WHEN** both tries failed
- **THEN** the status is "connected" and the state tells that the vehicle did not answer

#### Scenario: Try held for hours
- **WHEN** the sun goes away during the pause of a try
- **THEN** the state no longer tells that Nova is waking the vehicle, until the charge resumes

#### Scenario: Started after all
- **WHEN** the vehicle then starts by itself
- **THEN** the status is "charging" and the state tells neither
