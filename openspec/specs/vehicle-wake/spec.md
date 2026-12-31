# vehicle-wake Specification

## Purpose

Defines two options for vehicles that fall asleep while they wait: a short switch-off of the charger when a vehicle does not start, and a short charge when it is plugged in.

## Requirements

### Requirement: Both options are off by default
"Wake the vehicle" and "short charge" SHALL be one optional entry of the system record, both off by default and with an unreadable record, kept across restarts and cleared by a factory reset. A change SHALL apply without a restart. With the first off, Nova SHALL send no `$FD` of its own; with the second off, a plug-in SHALL start nothing.

#### Scenario: Options off
- **WHEN** both options are off and a vehicle stays in state 0x02 for 600 s after Nova's `$FE`
- **THEN** neither `$FS` nor `$FD` is sent

#### Scenario: Record of an earlier image
- **WHEN** Nova starts with a system record written before these options existed
- **THEN** both are off and the other settings are as stored

### Requirement: A vehicle that does not start is offered the charge again
With the wake option on, when fresh readings show state 0x02 for 60 s after an accepted `$FE` that Nova sent with a vehicle shown, Nova SHALL pause with `$FS` and resume by its rules for its own pause, with a switch-off of 10 s before the `$FE`. After a second failure it SHALL do the same with 30 s, after a third stop trying. State 0x01 or 0x03, a fault, a lost link or a controller restart SHALL end the 60 s.

#### Scenario: Vehicle that starts by itself
- **WHEN** the option is on and state 0x03 is read 7 s after `$FE`
- **THEN** no `$FD` is sent

#### Scenario: Vehicle woken by the first try
- **WHEN** a slot starts in mode Scheduled, `$FE` is sent, and the state stays 0x02 for 60 s
- **THEN** `$FS` is sent, `$FD` no earlier than 30 s later, and `$SC` then `$FE` no earlier than 10 s after `$FD`, and no `$FS` follows that `$FE` within 60 s while the gates stay open

#### Scenario: Try in mode Solar
- **WHEN** the sun decides, the surplus is steady, and the state stays 0x02 for 60 s after `$FE`
- **THEN** `$FS` is sent, and `$FD` only once a new steady surplus and the resume dwell have passed

#### Scenario: Pause of a try lost
- **WHEN** the `$FS` of a try gets no answer and the state stays 0x02
- **THEN** `$FS` is sent again until the controller sleeps or the vehicle starts

#### Scenario: Vehicle that never starts
- **WHEN** the state is 0x02 for 60 s after each of the three `$FE`
- **THEN** the second switch-off lasts at least 30 s, and no `$FS`, `$FD` or `$FE` is sent after the last 60 s

#### Scenario: Another vehicle after the start
- **WHEN** the vehicle is unplugged after `$FE` and another one, plugged in 60 s later, stays in state 0x02
- **THEN** no `$FD` is sent

#### Scenario: Start of a vehicle's own charge at plug-in
- **WHEN** a vehicle is plugged into a charger that is not paused and stays in state 0x02
- **THEN** no `$FD` is sent, since Nova sent no `$FE`

### Requirement: The tries are not repeated for the same plug-in
After two tries, with their switch-off or without, Nova SHALL make no other until state 0x03 is read, the unplug is confirmed, or the user ends a pause or a reached limit, starts a Boost, shows a badge to start or gives the start of `manual-start`. A resume that does none of these SHALL NOT count. A single reading of 0x01 SHALL NOT count as an unplug. A vehicle that went from state 0x03 to 0x02 without a pause by Nova, outside a short charge, SHALL get none until state 0x03 or an unplug.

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

#### Scenario: Manual start after the tries
- **WHEN** both tries failed in mode Scheduled, Off then Normal is chosen, the vehicle waits for its start, and Resume or a short press gives it
- **THEN** two tries are possible again, and a later Resume that starts nothing adds none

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

### Requirement: The switch-off starts only on an open relay
Before the `$FE` of a try Nova SHALL send `$GS`, and `$FD` as the next frame, at most 50 ms after the answer, only if it shows state 0xFE, a vehicle, the relay open and no boot lock, and no other state was read since. Later, `$GS` SHALL be sent again. Otherwise the rules of a resume SHALL apply without `$FD`. After `$FD`, `$FE` SHALL wait for the time of the try and every rule of a resume. There SHALL be one `$FD` at most per try.

#### Scenario: No vehicle
- **WHEN** the vehicle is unplugged during the pause of a try
- **THEN** no `$FD` is sent

#### Scenario: Stalled turn
- **WHEN** `$GS` shows state 0xFE with the relay open, Nova stalls for 400 ms, and the controller wakes and closes its relay meanwhile
- **THEN** `$GS` is sent again and no `$FD` is sent

#### Scenario: Relay still closed
- **WHEN** `$GS` shows state 0xFE with the relay flag 0x0040
- **THEN** no `$FD` is sent

### Requirement: A failed switch-off does not hold the charge
A `$FD` that is refused, or that gets no answer and leaves the controller in state 0xFE, SHALL be followed by `$FE` as without the switch-off.

#### Scenario: Refused
- **WHEN** `$FD` is answered `$NK` with its sequence id
- **THEN** `$SC`, then `$FE` are sent

#### Scenario: Reply lost
- **WHEN** the `$FD` of the first try gets no answer and the next reading shows state 0xFF
- **THEN** no other `$FD` is sent, and `$FE` is sent once 10 s have passed

### Requirement: Nova knows its own switch-off
State 0xFF SHALL count as Nova's when the last `$FD` sent since Nova started is its own, answered or not, whatever was read since, controller restarts included. A `$FD` from the console SHALL make it foreign until another state is read. Once the `$FE` of a try is sent, only a 0xFF read after its final answer SHALL count as still disabled.

#### Scenario: Reply lost, then a late report
- **WHEN** `$FD` gets no answer, an `$AT fe` arrives, the user pauses, then `$AT ff` arrives
- **THEN** `$FS` is sent

#### Scenario: Run by a restarting controller
- **WHEN** the controller restarts with the `$FD` in its buffer, reports its start, then state 0xFF, and the target is a pause
- **THEN** `$FS` is sent

#### Scenario: Console during a switch-off
- **WHEN** an installer sends `$FD` from the debug console 2 s after the `$FD` of a try
- **THEN** the status is "disabled" and Nova sends neither `$FS` nor `$FE`

#### Scenario: Old reading after the start
- **WHEN** the `$FE` of a try is answered `$OK` and no state was read since
- **THEN** no `$FS` is sent for the 0xFF read before

### Requirement: Load shedding counts no current during the switch-off
From the `$FD` of a try to its `$FE`, load shedding SHALL be told that Nova asks for 0 mA.

#### Scenario: House load rises
- **WHEN** the user limit is 16000 mA and during the switch-off the house load leaves 10000 mA
- **THEN** no `$SC` above 10 A is sent before the `$FE`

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

### Requirement: The session goes on during the switch-off
From its `$FD` to the next state other than 0xFF, Nova SHALL report the pause as resuming and the presence of the vehicle as unknown. The session, its limit and a Boost SHALL go on.

#### Scenario: Session kept
- **WHEN** a try runs in a session of 5000 Wh with a limit of 10000 Wh
- **THEN** the session goes on from 5000 Wh and the limit is still in force

#### Scenario: Unplugged during the switch-off
- **WHEN** the vehicle is unplugged 2 s after `$FD`
- **THEN** the session closes after two readings without a vehicle that follow the wake

### Requirement: A vehicle that arrives during a wait charges for a short time
With the short charge on, for 180 s from a plug-in Nova SHALL pass over a wait for the sun or the schedule, until state 0x03 has been read for 30 s. The current SHALL be the lower of 8000 mA and the permitted current. The start SHALL follow the rules of an automatic resume. Nova SHALL then wait again at once, or as in "A start in progress finishes first". A schedule turned off in mode Scheduled, or solar charging turned off in mode Solar, SHALL NOT be a wait.

#### Scenario: Plugged in before a slot
- **WHEN** the mode is Scheduled at 19:00 with a slot at 22:00, the user limit is 16000 mA, and a vehicle is plugged in
- **THEN** `$SC 8 V`, then `$FE` are sent after the resume dwell, `$FS` after 30 s of state 0x03, and the next `$FE` at the slot

#### Scenario: Plugged in at night in mode Solar
- **WHEN** the mode is Solar without sun and a vehicle is plugged in
- **THEN** it charges for 30 s, and `$FS` is sent without the solar hold

#### Scenario: Vehicle that asks for nothing
- **WHEN** the state stays 0x02 for 180 s after the plug-in
- **THEN** `$FS` is sent, no `$FD` is sent, and the charge waits for its slot

#### Scenario: Short charge, then a slot with the vehicle asleep
- **WHEN** both options are on, the vehicle ends its short charge itself after 10 s, and at the slot the state stays 0x02 for 60 s after `$FE`
- **THEN** a switch-off of 10 s follows

#### Scenario: Schedule turned off
- **WHEN** mode Scheduled and a schedule turned off were accepted at once and a vehicle is plugged in
- **THEN** no `$FE` is sent

#### Scenario: Start at the end of the time
- **WHEN** the user limit is 16000 mA, outside a slot, and the `$FE` of a short charge is sent 179 s after the plug-in
- **THEN** no `$SC` above 8 A is sent before the charge pauses

#### Scenario: Short charge that runs into its slot
- **WHEN** the slot starts 120 s after the plug-in, the vehicle is in state 0x02 and stays there
- **THEN** the 60 s of the first try start with the slot

#### Scenario: Low limit
- **WHEN** the user limit is 6000 mA and a vehicle is plugged in before a slot
- **THEN** no `$SC` above 6 A is sent

#### Scenario: Nova restarts with a vehicle plugged in
- **WHEN** Nova starts in mode Scheduled outside a slot with a vehicle connected
- **THEN** no short charge starts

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
