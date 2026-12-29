# charge-schedule Specification

## Purpose

Defines mode Scheduled: the weekly slots in which Nova charges, what happens outside them, the optional energy goal, and the behaviour without a known time.

## Requirements

### Requirement: Slots are weekly and in local time
The schedule SHALL hold 1 to 6 slots while it is on. A slot SHALL have at least one day of the week, a start and an end in minutes of local time. An end that is not after the start SHALL be on the next day, and the slot SHALL belong to the day it starts; equal start and end SHALL last 24 h. Slots MAY touch or overlap: Nova is in a slot when it is in any of them.

#### Scenario: Night slot
- **WHEN** a slot is Monday to Friday 22:00 to 06:00
- **THEN** Saturday 05:59 is in the slot, Saturday 06:00 is not, and Monday 05:00 is not

#### Scenario: Slots that touch
- **WHEN** one slot ends at 00:00 and another starts at 00:00 the same night
- **THEN** a charge runs through midnight without a pause

#### Scenario: On without a slot
- **WHEN** a client turns the schedule on with no slot, or with a slot without a day
- **THEN** it is refused and nothing changes

### Requirement: Nova is in a slot or not at every instant
Nova SHALL compare the present local time with the slots, never count edges, so a clock correction, a change of zone, a change of slots or a restart SHALL give at once the state of the present time. A pause or a permission due at an edge SHALL be decided within 2000 ms of it, except as in "A start in progress finishes first".

#### Scenario: Slot changed during a charge
- **WHEN** the mode is Scheduled, a charge runs in a slot until 06:00, and at 03:00 the slot is changed to end at 02:00
- **THEN** the charge pauses at once

#### Scenario: Slots changed twice in a minute
- **WHEN** the mode is Scheduled at 14:20:05, and the slots are changed to hold 14:20 at 14:20:10, then not to hold it at 14:20:50
- **THEN** the schedule gate opens, then closes, each within 2000 ms of its change

#### Scenario: Clock corrected backwards over an edge
- **WHEN** a slot started at 22:00:00 and a time sample then sets the clock back to 21:59:50
- **THEN** the charge is paused at most once, and starts again by the resume rules

### Requirement: A start in progress finishes first
While a start of Nova's is in progress, as `solar-divert` defines it, a change by which the schedule no longer allows the charge, or a Boost ends, SHALL take effect only once its outcome is read, 15000 ms at most after the first start command; who decided before SHALL decide until then. A mode chosen by the user in which the sun decides, solar charging disabled, a pause, mode Off, any other gate and every current cap SHALL NOT wait. A start in progress SHALL never open the schedule gate.

#### Scenario: Boost stopped at once
- **WHEN** a Boost ends an external stop in mode Solar without sun, `$FE` is sent, and the Boost is stopped 1 s later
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

### Requirement: A start without an answer gives an external stop back
When what allowed a start is gone and its command still has no final answer, the resume behind it SHALL be cancelled: an external stop that it was to end SHALL be in force again, until a reading shows the controller awake or a new resume. A mode chosen by the user in which the sun decides SHALL cancel nothing. A resume whose start command has not been sent, or accepted while only the start in progress kept who decides, SHALL wait for the sun or the schedule.

#### Scenario: Boost stopped, no answer
- **WHEN** a Boost ends an external stop in mode Scheduled outside the slots, `$FE` gets no final answer, the state is still read as 0xFE, and the Boost is stopped 1 s later
- **THEN** the schedule gate closes 15000 ms after the first `$FE` at the latest, the status is "paused externally", and the next slot sends no `$FE` and no `$SB`

#### Scenario: Wake proved later
- **WHEN** the same happens, and state 0x03 is read after the gate closed
- **THEN** `$FS` is sent, the status becomes a pause by Nova for the schedule, and the next slot starts the charge

#### Scenario: Slot ends, no answer
- **WHEN** a resume of an external stop is accepted in a slot, `$FE` is sent 1 s before the slot ends and gets no final answer
- **THEN** the status is "paused externally" once the gate is closed

#### Scenario: Boost stopped before the start command
- **WHEN** a Boost is accepted on an external stop inside the minimum off time, and is stopped before `$FE` is sent
- **THEN** no `$FE` is sent before the next slot, and the next slot starts the charge

#### Scenario: Mode Scheduled chosen, no answer
- **WHEN** a resume of an external stop is accepted in mode Normal, `$FE` is sent and gets no final answer, and mode Scheduled is set outside the slots
- **THEN** the schedule gate closes 15000 ms after the first `$FE` at the latest, and the status is "paused externally"

#### Scenario: Start by the sun, no answer
- **WHEN** a resume of an external stop is accepted while the sun decides, `$FE` gets no final answer, and mode Scheduled is set outside the slots, or the sun option is turned off
- **THEN** the schedule gate closes 15000 ms after the first `$FE` at the latest, the status is "paused externally", and the next slot starts nothing

#### Scenario: Resume after the Boost was stopped
- **WHEN** a Boost ends an external stop in mode Scheduled outside the slots, `$FE` gets no final answer, the Boost is stopped, and the user resumes within the 15000 ms
- **THEN** the resume is accepted, waits once the schedule gate is closed, and the next slot starts the charge

#### Scenario: Mode Solar chosen, no answer
- **WHEN** a Boost ends an external stop in mode Scheduled, `$FE` is sent and gets no final answer, the link stays up, and mode Solar is set
- **THEN** the sun decides in the same turn and the resume waits for it, as after the same change from mode Normal today

#### Scenario: Cloud in mode Solar
- **WHEN** a resume of an external stop is accepted in mode Solar, `$FE` is sent and gets no final answer, the link stays up, and the sun is lost for 15000 ms
- **THEN** the pause is Nova's and the sun starts the charge again, as before this change

### Requirement: Clock changes shift no slot
When local time jumps forward, the part of a slot inside the missing hour SHALL NOT exist. When an hour is repeated, a slot inside it SHALL hold both times.

#### Scenario: Summer time begins
- **WHEN** a slot is 22:00 to 06:00 in Paris on the night when 02:00 becomes 03:00
- **THEN** the charge is allowed for 7 h and ends at 06:00 local time

#### Scenario: Summer time ends
- **WHEN** the same slot is on the night when 03:00 becomes 02:00
- **THEN** the charge is allowed for 9 h and ends at 06:00 local time

#### Scenario: Slot inside the missing hour
- **WHEN** a slot is 02:10 to 02:50 on the night when 02:00 becomes 03:00
- **THEN** nothing is charged that night and the slot works the night after

### Requirement: Mode Scheduled needs the schedule
A change to mode Scheduled SHALL be refused, with nothing changed, while the schedule is off. Turning the schedule off SHALL be refused while the mode is Scheduled. If both are accepted at once, nothing SHALL charge, the sun included, until another mode is chosen or a schedule is turned on. Nova SHALL never change the mode by itself.

#### Scenario: Schedule off
- **WHEN** the schedule is off and a client asks for mode Scheduled
- **THEN** the command is refused with reason "schedule off" and the mode is unchanged

#### Scenario: Turned off in mode Scheduled
- **WHEN** the mode is Scheduled and a client turns the schedule off
- **THEN** it is refused and the slots stay

#### Scenario: Both accepted at once
- **WHEN** mode Scheduled and a schedule turned off, with the sun option on, are accepted in the same control turn, in either order and in full sun
- **THEN** the schedule gate is closed, nothing charges, and modes Normal, Solar and Off are accepted

### Requirement: Mode Scheduled charges in the slots
In mode Scheduled and in a slot, once the delay of "A slot can start after a random delay" has passed, Nova SHALL decide as in mode Normal. Outside every slot, without the sun option, the gate "waiting for the schedule" SHALL be closed, except during the short charge of `vehicle-wake`. At the end of a slot the charge SHALL pause; at the start of the next one it SHALL resume by the rules of a pause by Nova.

#### Scenario: Plugged in the evening
- **WHEN** the mode is Scheduled with a slot 22:00 to 06:00, the short charge of `vehicle-wake` is off, and a car is plugged in at 19:00
- **THEN** it is paused by Nova for the gate "waiting for the schedule", and with no random start window, charging starts between 22:00:00 and 22:01:00

#### Scenario: End of the slot
- **WHEN** a charge runs at 06:00 when the slot ends, without the sun option
- **THEN** `$FS` is sent by 06:00:04, and charging starts by itself at the next slot if the car is still connected

#### Scenario: User pause before the slot
- **WHEN** the user paused the charge at 21:00 and the slot starts at 22:00
- **THEN** no `$FE` is sent until the user resumes

#### Scenario: Load shedding in a slot
- **WHEN** the load shedding cap is 0 mA during a slot
- **THEN** the charge is paused as in mode Normal

### Requirement: The sun may decide outside the slots
With the schedule on, the sun option on and solar charging enabled, Nova SHALL decide as in mode Solar outside the slots, and in a slot once the goal is reached, and the schedule gate SHALL stay open. With solar charging disabled the sun option SHALL have no effect and SHALL stay stored.

#### Scenario: Sun by day, slot by night
- **WHEN** the sun option is on, the slot is 22:00 to 06:00, and the surplus allows 8 A steadily at 14:00
- **THEN** the car charges at 8 A at 14:00, and at its user limit from 22:00

#### Scenario: Goal reached in a slot with sun
- **WHEN** a slot is 12:00 to 16:00, the sun option is on, the charge runs at 16 A, and the goal is reached at 13:00 while the sun allows 8 A
- **THEN** the charge goes on at 8 A in the same control turn, a later cloud holds it at 6 A for the hold time, then it pauses, and the slot starts nothing more

#### Scenario: Goal reached in a slot without sun
- **WHEN** the same goal is reached while there is not enough sun
- **THEN** the charge pauses at once, without the hold

#### Scenario: Solar charging turned off
- **WHEN** the sun option is on and the installer disables solar charging
- **THEN** Nova waits for the slots outside them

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
- **WHEN** the goal was reached, a power cut restarts both, load shedding at 0 mA keeps the boot lock, the car is swapped for another during that time, the shedding ends and a slot starts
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

### Requirement: Without a known time Nova is outside the slots
While the wall clock is unset, Nova SHALL be outside every slot in mode Scheduled and SHALL report that the time is unknown. The sun option and Boost SHALL keep working. Once the time is known the slots SHALL apply at once.

#### Scenario: Power cut at night without Internet
- **WHEN** power returns at 02:00 in a slot, the car is connected, and no time server answers
- **THEN** the charge waits, the state says that the time is unknown, and charging starts by itself once a time sample is accepted

#### Scenario: Internet lost later
- **WHEN** the clock was set and the Internet connection is lost for a week without a restart
- **THEN** the slots go on

### Requirement: A resume while waiting for the schedule is accepted
In mode Scheduled, while the schedule gate is the only closed gate and every cap is at least 6000 mA, a resume command, a short press and a change from Off to Scheduled SHALL be accepted as with every gate open. An accepted one SHALL end the user pause and the external stop and become a pause by Nova for that gate, ended by the next slot.

#### Scenario: Resume in the evening
- **WHEN** the user paused at 19:00 in mode Scheduled and sends resume at 20:00, with a slot at 22:00
- **THEN** the command is accepted, no `$FE` is sent before 22:00, and the charge starts by itself in the slot

#### Scenario: Off then Scheduled outside the slots
- **WHEN** the status is "paused externally", mode Off is set, and mode Scheduled is set outside the slots
- **THEN** nothing is sent before the slot, and exactly one `$FE` is sent in it

#### Scenario: Another gate closed
- **WHEN** the schedule gate and the heartbeat gate are closed and the user sends resume
- **THEN** it is refused with both gates and no pause ends

#### Scenario: Load shedding too
- **WHEN** no slot is in force, the load shedding cap is 4000 mA, and the user sends resume
- **THEN** it is refused and the pause of the user stays

### Requirement: Waiting for the schedule follows the rules of waiting for the sun
The requirements "A resume in mode Solar waits for the sun" and "A resume that waits for the sun can be undone in place" SHALL hold in mode Scheduled, for the sun when the sun decides and for the next slot otherwise.

#### Scenario: Second press
- **WHEN** a short press ended a user pause outside the slots and another follows a minute later
- **THEN** the charge is paused by the user and the next slot starts nothing

#### Scenario: Resume without sun outside the slots
- **WHEN** the sun decides in mode Scheduled, there is no surplus, and the user resumes a charge that they had paused
- **THEN** the charge starts with the sun or with the next slot, whichever comes first

#### Scenario: Nova restarts while waiting
- **WHEN** Nova paused the charge at the end of a slot, a reading confirmed it, and Nova alone restarts before the next slot
- **THEN** the pause is still Nova's and the next slot starts the charge

### Requirement: The schedule writes only when it is changed
A slot that starts or ends, a goal reached, and a time sample SHALL cause no write to flash and no change of the settings revision.

#### Scenario: A week of slots
- **WHEN** mode Scheduled runs for 7 days with two slots a day and no user action
- **THEN** the user record is never written, and the energy meter as often as for the same charges in mode Normal

### Requirement: A slot can start after a random delay
The schedule SHALL hold a random start window of 0 to 60 min, 0 by default. When Nova goes from outside every slot into one, it SHALL behave as outside every slot for a delay of whole minutes, from 0 to the window, and at most half the real time from that start to the next moment outside every slot. The end of the slot SHALL NOT move.

#### Scenario: Delayed start
- **WHEN** the window is 30 min, the slot is 22:00 to 06:00 and the delay of the day is 17 min
- **THEN** charging starts between 22:17:00 and 22:18:00 and pauses at 06:00

#### Scenario: Never early
- **WHEN** any window, slot, day and charger are taken
- **THEN** no charge starts before the planned start of the slot because of the window

#### Scenario: Slots that touch, with a window
- **WHEN** one slot ends at 00:00 and another starts at 00:00 the same night, with a window of 30 min
- **THEN** a charge runs through midnight without a pause

#### Scenario: Start inside another slot
- **WHEN** the slots are 22:00 to 06:00 and 23:00 to 01:00, with a window of 60 min
- **THEN** only the start of 22:00 is delayed, and the slot of 23:00 changes nothing

#### Scenario: Short slot
- **WHEN** the slot lasts 20 min and the window is 60 min
- **THEN** the delay is at most 10 min

#### Scenario: Slot cut short by summer time
- **WHEN** the slot is 01:50 to 03:10 in Paris on the night when 02:00 becomes 03:00, and the window is 60 min
- **THEN** the delay is at most 10 min, and the slot still charges

#### Scenario: Summer time begins during the delay
- **WHEN** the slot is 01:50 to 06:00 on the same night, with a delay of 30 min
- **THEN** charging starts between 03:20:00 and 03:21:00

#### Scenario: Repeated hour
- **WHEN** the slot is 01:50 to 06:00 in Paris on the night when 03:00 becomes 02:00, with a delay of 20 min
- **THEN** charging starts at 02:10 and is not paused when the clock goes back to 02:00

#### Scenario: Always in a slot
- **WHEN** the slots cover the whole week
- **THEN** no delay applies

#### Scenario: Window set to 0 during the delay
- **WHEN** the user sets the window to 0 during a delay
- **THEN** the slot applies at once

### Requirement: The delay is fixed for a start and spread between chargers
The delay of a start SHALL stay the same after a restart, a clock correction or a new plug-in. It SHALL be spread over the window between chargers and between days.

#### Scenario: Restart during the delay
- **WHEN** Nova restarts at 22:05 with a delay of 17 min for this start
- **THEN** charging starts at the same time as without the restart

#### Scenario: Neighbouring chargers
- **WHEN** 1000 chargers with consecutive identifiers have the same slot and a window of 30 min
- **THEN** every minute of the window is used, and none by more than twice its share

### Requirement: The delay holds back only the slot
During the delay, a Boost SHALL start at once, the sun option SHALL decide as outside the slots, and a resume by the user SHALL be accepted as a wait for the schedule. The next schedule change reported SHALL be the end of the delay, before the slot as well as during the delay.

#### Scenario: Boost during the delay
- **WHEN** the user starts a Boost during the delay
- **THEN** the charge starts without waiting for the delay

#### Scenario: Sun during the delay
- **WHEN** the sun option is on, the delay runs, and the surplus allows 8 A steadily
- **THEN** the car charges at 8 A, and at its user limit once the delay ends

#### Scenario: Time shown before the slot
- **WHEN** it is 21:00, the slot starts at 22:00 and its delay is 17 min
- **THEN** the next change reported is 22:17
