## REMOVED Requirements

### Requirement: A start without an answer gives an external stop back
**Reason**: a resume is final: nothing is brought back.
**Migration**: replaced by "A start without an answer becomes Nova's own pause".

## MODIFIED Requirements

### Requirement: A start in progress finishes first
While a start of Nova's is in progress, as `solar-divert` defines it, a change by which the schedule no longer allows the charge, or a Boost ends, SHALL take effect only once its outcome is read, 15000 ms at most after the first start command; who decided before SHALL decide until then. A mode chosen by the user in which the sun decides, solar charging disabled, a pause, mode Off, any other gate and every current cap SHALL NOT wait. A start in progress SHALL never open the schedule gate.

#### Scenario: Boost stopped at once
- **WHEN** a Boost ends a user pause in mode Solar without sun, `$FE` is sent, and the Boost is stopped 1 s later
- **THEN** Nova waits for the next state reading, then sends `$FS`, and the pause is Nova's

#### Scenario: Start without an answer
- **WHEN** `$FE` is sent 1 s before the end of a slot and neither it nor the state is answered
- **THEN** the schedule gate closes at the latest 15000 ms after the first `$FE`, repeated or not

#### Scenario: Off during the start
- **WHEN** a Boost has just sent `$FE` and mode Off is set
- **THEN** `$FS` is the next control frame

#### Scenario: Mode Scheduled chosen during a start by the sun
- **WHEN** a charge starts in mode Solar, `$FE` is answered, no state is read yet, and mode Scheduled is set outside the slots without the sun option
- **THEN** Nova waits for the next state reading, then sends `$FS`, the pause is Nova's and the next slot starts the charge

#### Scenario: Sun option turned off during a start
- **WHEN** the same start happens in mode Scheduled outside the slots, and the sun option is turned off
- **THEN** the result is the same

### Requirement: A resume while waiting for the schedule is accepted
In mode Scheduled, while the schedule gate is the only closed gate and every cap is at least 6000 mA, a resume command, a short press and a change from Off to Scheduled SHALL be accepted as with every gate open. An accepted one SHALL end the user pause and become a pause by Nova for that gate, ended by the next slot.

#### Scenario: Resume in the evening
- **WHEN** the user paused at 19:00 in mode Scheduled and sends resume at 20:00, with a slot at 22:00
- **THEN** the command is accepted, no `$FE` is sent before 22:00, and the charge starts by itself in the slot

#### Scenario: Off then Scheduled outside the slots
- **WHEN** the status is "paused by Nova (user pause)", mode Off is set, and mode Scheduled is set outside the slots
- **THEN** nothing is sent before the slot, and exactly one `$FE` is sent in it

#### Scenario: Another gate closed
- **WHEN** the schedule gate and the heartbeat gate are closed and the user sends resume
- **THEN** it is refused with both gates and no pause ends

#### Scenario: Load shedding too
- **WHEN** no slot is in force, the load shedding cap is 4000 mA, and the user sends resume
- **THEN** it is refused and the pause of the user stays

### Requirement: Waiting for the schedule follows the rules of waiting for the sun
The requirements "A resume in mode Solar waits for the sun" and "A resume that waits for the sun can be undone" SHALL hold in mode Scheduled, for the sun when the sun decides and for the next slot otherwise.

#### Scenario: Second press
- **WHEN** a short press ended a user pause outside the slots and another follows a minute later
- **THEN** the charge is paused by the user and the next slot starts nothing

#### Scenario: Resume without sun outside the slots
- **WHEN** the sun decides in mode Scheduled, there is no surplus, and the user resumes a charge that they had paused
- **THEN** the charge starts with the sun or with the next slot, whichever comes first

#### Scenario: Nova restarts while waiting
- **WHEN** Nova paused the charge at the end of a slot, a reading confirmed it, and Nova alone restarts before the next slot
- **THEN** the pause is still Nova's and the next slot starts the charge

### Requirement: A goal ends what the slots add
The optional goal SHALL be an energy of 1000 to 200000 Wh, counted from plug-in, sun and Boost included. Once the session reaches it, Nova SHALL behave as outside every slot until it has seen the vehicle leave. The goal SHALL stay set for the next sessions. After a restart the count SHALL go on from the last stored one, at most 300 s of charging behind.

#### Scenario: Sunny day before the slot
- **WHEN** the goal is 15000 Wh, the sun gave 9000 Wh, and the slot starts
- **THEN** the slot gives 6000 Wh and the charge then pauses

#### Scenario: Goal already reached
- **WHEN** the sun gave 16000 Wh of a goal of 15000 Wh before the slot
- **THEN** the slot starts nothing, and the sun may go on outside and inside the slot

#### Scenario: Next car after a power cut
- **WHEN** the goal was reached, a power cut restarts Nova and the controller during the wait, only the schedule gate is closed, the car leaves an hour later and another is plugged in before the next slot
- **THEN** the second car charges in that slot until its own session reaches the goal

#### Scenario: Car swapped behind the boot lock
- **WHEN** the goal was reached, a power cut restarts both, an unreadable installer record keeps the boot lock, the car is swapped for another during that time, the record is written again and a slot starts
- **THEN** no `$FE` is sent, `goal_reached` is true, and a Boost charges the second car

#### Scenario: Departure seen after the lock
- **WHEN** the same happens, and the second car is unplugged after the lock was released, read absent twice, and plugged in again in a slot
- **THEN** it charges until its own session reaches the goal

#### Scenario: Power cut before the count is saved
- **WHEN** the goal is 15000 Wh, the meter was last stored at 14600 Wh, the goal is reached, and a power cut restarts both with the same car, in the same slot once the time is known
- **THEN** the slot gives 400 Wh more and the charge pauses

#### Scenario: Power cut after the count is saved
- **WHEN** the same power cut comes once 15000 Wh is stored
- **THEN** no `$FE` is sent in the slot

#### Scenario: Power cut with a session limit reached too
- **WHEN** a session limit was reached and stored, the meter was last stored below the goal, and a power cut restarts both in a slot
- **THEN** no `$FE` is sent, and the closed gate is "session limit reached"

#### Scenario: Goal raised
- **WHEN** the goal of 15000 Wh is reached in a slot and the user raises it to 20000 Wh
- **THEN** the charge resumes by the rules of a pause by Nova

#### Scenario: Next car
- **WHEN** the goal was reached, the car is unplugged and another is plugged in during a slot
- **THEN** the second car charges until its own session reaches the goal

#### Scenario: Car swapped during a shedding stop
- **WHEN** the goal was reached, a power cut restarts both, load shedding at 0 mA holds the charge, and the car is swapped for another once the lock is released
- **THEN** the second car charges in the next slot, once the shedding ends, until its own session reaches the goal

## ADDED Requirements

### Requirement: A start without an answer becomes Nova's own pause
When what allowed a start is gone and its command still has no final answer, the gate SHALL close 15000 ms after the first `$FE` at the latest, and the pause SHALL be Nova's own: the sun or the next slot starts the charge. A mode chosen by the user in which the sun decides SHALL cancel nothing.

#### Scenario: Boost stopped, no answer
- **WHEN** a Boost ends a user pause in mode Scheduled outside the slots, `$FE` gets no final answer, the state is still read as 0xFE, and the Boost is stopped 1 s later
- **THEN** the schedule gate closes 15000 ms after the first `$FE` at the latest, the status is a pause by Nova for the schedule, and the next slot sends one `$FE`

#### Scenario: Wake proved later
- **WHEN** the same happens, and state 0x03 is read after the gate closed
- **THEN** `$FS` is sent, the status becomes a pause by Nova for the schedule, and the next slot starts the charge

#### Scenario: Slot ends, no answer
- **WHEN** a resume is accepted in a slot, `$FE` is sent 1 s before the slot ends and gets no final answer
- **THEN** the status is a pause by Nova for the schedule once the gate is closed

#### Scenario: Boost stopped before the start command
- **WHEN** a Boost is accepted on a user pause inside the minimum off time, and is stopped before `$FE` is sent
- **THEN** no `$FE` is sent before the next slot, and the next slot starts the charge

#### Scenario: Mode Scheduled chosen, no answer
- **WHEN** a resume is accepted in mode Normal, or while the sun decides, `$FE` is sent and gets no final answer, and mode Scheduled is set outside the slots
- **THEN** the schedule gate closes 15000 ms after the first `$FE` at the latest, and the next slot starts the charge

#### Scenario: Resume after the Boost was stopped
- **WHEN** a Boost ends a user pause in mode Scheduled outside the slots, `$FE` gets no final answer, the Boost is stopped, and the user resumes within the 15000 ms
- **THEN** the resume is accepted, waits once the schedule gate is closed, and the next slot starts the charge

#### Scenario: Mode Solar chosen, no answer
- **WHEN** a Boost ends a user pause in mode Scheduled, `$FE` is sent and gets no final answer, the link stays up, and mode Solar is set
- **THEN** the sun decides in the same turn and the resume waits for it, as after the same change from mode Normal today

#### Scenario: Cloud in mode Solar
- **WHEN** a resume of a user pause is accepted in mode Solar, `$FE` is sent and gets no final answer, the link stays up, and the sun is lost for 15000 ms
- **THEN** the pause is Nova's and the sun starts the charge again

#### Scenario: Pause after the Boost
- **WHEN** the same Boost is stopped without an answer, and the user then pauses
- **THEN** no slot starts the charge until a resume
