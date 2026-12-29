# boost Specification

## Purpose

Defines Boost: a temporary request to charge now, without waiting for the sun or for a slot, inside every current limit and protection. It is a request, not a mode.

## Requirements

### Requirement: Boost charges now for a time or until unplug
A Boost SHALL be started for 900 to 86400 s, or without a time, until the vehicle is unplugged. While it runs in mode Solar or Scheduled, Nova SHALL decide as in mode Normal: no solar cap, no schedule gate, no goal. The mode SHALL NOT change. It SHALL need neither a known time nor a connected vehicle. Starting one while another runs SHALL replace it.

#### Scenario: Boost at night in mode Solar
- **WHEN** the mode is Solar, there is no sun, the user limit is 16000 mA, and a Boost of 7200 s starts
- **THEN** the charge starts at 16000 mA, the mode stays Solar, and the remaining time is reported

#### Scenario: Boost before a slot
- **WHEN** the mode is Scheduled at 19:00 with a slot at 22:00 and a Boost of 3600 s starts
- **THEN** the car charges until 20:00, waits, and charges again from 22:00

#### Scenario: Until unplug
- **WHEN** a Boost without a time starts in mode Solar at 19:00 and the car stays connected until 08:00
- **THEN** the mode decides nothing until the car is unplugged, then decides for the next car

#### Scenario: No clock
- **WHEN** the wall clock is unset and a Boost starts in mode Scheduled
- **THEN** the car charges for the whole time of the Boost

#### Scenario: Duration out of range
- **WHEN** a Boost of 300 s or of 100000 s is requested
- **THEN** it is refused with the bounds and nothing changes

### Requirement: Boost never passes a current limit or a protection
A Boost SHALL change no cap other than the solar cap, and no gate other than "waiting for the schedule". The user limit, installer maximum, cable, controller maximum, load shedding and every other gate SHALL apply as in mode Normal. Its time SHALL go on while one of them pauses the charge.

#### Scenario: User limit
- **WHEN** the user limit is 10000 mA and a Boost runs
- **THEN** the permitted current is at most 10000 mA

#### Scenario: Load shedding during a Boost
- **WHEN** a Boost of 7200 s runs and load shedding pauses the charge for 600 s
- **THEN** the charge resumes by the load shedding rules, and the Boost still ends 7200 s after its start

#### Scenario: Any sequence
- **WHEN** any sequence of Boosts, readings, limits and faults is run in modes Solar and Scheduled
- **THEN** in every control turn the permitted current is at most the lowest of the other caps of that turn

### Requirement: Starting a Boost is a resume
A Boost SHALL be accepted when a resume would be, judged as if the Boost already ran, and SHALL then have the effects of a resume: it ends a user pause, an external stop and a reached session limit, also when it replaces a running Boost. Within the minimum off time it SHALL be accepted and the start deferred. In mode Off, with another gate closed, or in state 0xFF not from `vehicle-wake`, it SHALL be refused and change nothing. In mode Normal it SHALL be refused as useless.

#### Scenario: After a user pause
- **WHEN** the user paused the charge an hour ago in mode Solar and starts a Boost with no sun
- **THEN** the pause ends and `$FE` is sent

#### Scenario: Just after the end of a slot
- **WHEN** a slot ended 10 s ago and the user starts a Boost
- **THEN** it is accepted, `$FE` is sent when the minimum off time ends, and the state shows that time

#### Scenario: Session limit reached
- **WHEN** a session limit is reached and the user starts a Boost
- **THEN** the session limit ends and the charge resumes

#### Scenario: Sent again after the session limit
- **WHEN** a Boost of 14400 s runs, a session limit was reached 60 s ago, and a client sends the same Boost
- **THEN** no session limit is in force, `$FE` is sent, and the Boost ends 14400 s after the second request

#### Scenario: Sent again before the session limit
- **WHEN** a Boost runs with a session limit of 10000 Wh, of which 9900 Wh are counted, and a client sends the same Boost
- **THEN** the session limit stays, and the charge pauses at 10000 Wh

#### Scenario: Sent again behind load shedding
- **WHEN** a Boost runs, its session limit is reached, the load shedding cap is 0 mA, and a client sends the same Boost
- **THEN** it is refused with the closed gate, the session limit stays reached, and the first Boost keeps its end

#### Scenario: Heartbeat unavailable
- **WHEN** the heartbeat gate is closed and the user starts a Boost
- **THEN** it is refused with the closed gate, and no Boost runs

#### Scenario: Mode Normal
- **WHEN** a Boost is requested in mode Normal
- **THEN** it is refused with reason "nothing to boost"

### Requirement: What ends a Boost
A Boost SHALL end at its time if it has one, at a stop command, at a change of mode, at a pause by command or by the button, at a badge stop, when the vehicle is unplugged, and at any restart of Nova. A fault, a link cut, a controller reboot, load shedding, a slot edge, or a session limit reached SHALL NOT end it.

#### Scenario: Unplugged
- **WHEN** a Boost of 14400 s runs, the car is unplugged after 3600 s, and another car is plugged in
- **THEN** no Boost runs and the mode decides for the second car

#### Scenario: Pause by the button
- **WHEN** a short press pauses a boosted charge, and another press resumes it a minute later in mode Scheduled outside the slots
- **THEN** no Boost runs and the charge waits for the slot

#### Scenario: Session limit during a Boost
- **WHEN** a Boost of 14400 s runs with a session limit of 10000 Wh, reached after 7200 s
- **THEN** the charge pauses for the session limit, the state still shows the Boost, and a pause command then ends the Boost

#### Scenario: Power cut
- **WHEN** a Boost runs in mode Solar without sun and power is cut, then restored
- **THEN** no Boost runs and the charge waits for the sun

#### Scenario: Same mode again
- **WHEN** a Boost runs in mode Solar and a client sets mode Solar again
- **THEN** the Boost goes on

#### Scenario: Stop at the charger
- **WHEN** the driver stops a boosted charge by badge
- **THEN** the Boost ends in the same control turn, the target is pause and a later slot cannot restart the car without new permission

### Requirement: The end of a Boost gives the charge back to the mode
When a Boost ends without a pause, the mode SHALL decide in the same control turn, or as in "A start in progress finishes first": in a slot the charge SHALL go on without a pause; when the sun decides, "A charge handed over by the clock needs sun at once" SHALL apply; otherwise the charge SHALL pause.

#### Scenario: Ends inside a slot
- **WHEN** a Boost started at 21:00 ends at 23:00 in a slot from 22:00
- **THEN** the charge goes on without a relay cycle

#### Scenario: Ends without sun
- **WHEN** a Boost ends in mode Solar with no surplus
- **THEN** the charge pauses at once and waits for the sun

### Requirement: Boost writes nothing
A Boost SHALL be kept in RAM only. Starting, ending or stopping one SHALL cause no write to flash, except the write of a session limit that it ends.

#### Scenario: Boost flood
- **WHEN** a client starts and stops a Boost in turn, one command a second for 600 s, in mode Solar without sun, with a car and a controller that answers every command
- **THEN** 10 to 20 charges start, each at least 30000 ms after the previous stop, and the user record is not written

#### Scenario: Same charge with and without a Boost
- **WHEN** the same charge of 3600 s is run in mode Normal, and with a Boost in mode Solar
- **THEN** the energy meter is written as often in both, and the user record in neither
