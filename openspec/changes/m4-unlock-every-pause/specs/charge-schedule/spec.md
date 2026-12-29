## MODIFIED Requirements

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
