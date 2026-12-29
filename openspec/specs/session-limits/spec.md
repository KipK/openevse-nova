# session-limits Specification

## Purpose

Defines the session limit: a charging time, an energy, a state of charge or a range at which Nova pauses the current charge, how it is reached, what ends it, and what remains of it after a restart. It is a convenience, not a protection.

## Requirements

### Requirement: One session limit at a time
Nova SHALL accept a session limit as a charging time of 300 to 86400 s, an energy of 1000 to 200000 Wh, a state of charge of 1 to 100 %, or a range of 10 to 1000 km or mi, and SHALL refuse any other value with its bounds. Setting one SHALL replace the one in force, reached or not, except a reached vehicle limit asked again. It SHALL be accepted in every mode, during a pause, and with no vehicle connected. Setting or removing one SHALL end no user pause and no external stop.

#### Scenario: Energy replaces time
- **WHEN** a limit of 7200 s is in force with 1800 s counted, and a limit of 10000 Wh is set
- **THEN** the only limit is 10000 Wh with 0 Wh counted

#### Scenario: State of charge replaces energy
- **WHEN** a limit of 10000 Wh is in force and a limit of 80 % is set with the state of charge available
- **THEN** the only limit is 80 %

#### Scenario: Out of range
- **WHEN** a limit of 200 s, of 250000 Wh, of 101 % or of 5 km is requested
- **THEN** it is refused with its bounds and the limit in force is unchanged

#### Scenario: Set during a user pause
- **WHEN** the user paused the charge and sets a limit of 7200 s
- **THEN** the limit is accepted and the user pause stays

### Requirement: The limit counts charging from when it is set
A limit in time or energy SHALL count the energy and the charging time of the session, by the rules of `energy-meter`, from the moment it is set. Set with no vehicle connected, it SHALL count from the next plug-in. Pauses, and charging that Nova cannot read, SHALL NOT count.

#### Scenario: Set during a charge
- **WHEN** the session is at 6000 Wh and a limit of 10000 Wh is set
- **THEN** the charge pauses when the session reaches 16000 Wh

#### Scenario: Pause during the limit
- **WHEN** a limit of 7200 s is set, the charge runs 3600 s, is paused 1800 s, then runs again
- **THEN** the limit is reached after 3600 s more of charging, within 5 s

#### Scenario: Set before plug-in
- **WHEN** the last session shows 12400 Wh, no vehicle is connected, a limit of 10000 Wh is set, and a vehicle is plugged in an hour later
- **THEN** 0 Wh are counted until the plug-in, the limit is not reached, and it counts from that plug-in

#### Scenario: Link lost during the limit
- **WHEN** the controller link is down for 600 s while the car charges at the fallback current
- **THEN** nothing is counted in that time, and counting goes on once the link is synced

### Requirement: A reached limit pauses the charge
When the counted value reaches the limit, Nova SHALL close the gate "session limit reached" in the same control turn and keep it closed until the limit ends. The pause SHALL follow the rules of every other gate. The limit SHALL NOT change a current.

#### Scenario: Time reached
- **WHEN** a limit of 7200 s reaches its last second while the controller charges at 16 A
- **THEN** `$FS` is the next control frame, the status is "paused by Nova (gate)", and the closed gate "session limit reached" is reported

#### Scenario: Controller wakes by itself
- **WHEN** the limit is reached and the controller reports state 0x03 on its own
- **THEN** `$FS` is sent again within 1000 ms

#### Scenario: Other gates
- **WHEN** the limit is reached and the heartbeat is lost, then comes back
- **THEN** both gates are reported while closed, and the charge stays paused after the heartbeat is back

### Requirement: Unplugging ends the limit
The end of a session, as `energy-meter` defines it, SHALL end the limit, reached or not. A first known absence of the vehicle after a start of Nova SHALL also end it when the limit is reached, when it had counted from a session already begun, or when the restored session was open; otherwise the limit SHALL wait for the next plug-in. A plug-in that Nova sees SHALL never find a reached limit.

#### Scenario: Next car
- **WHEN** a limit was reached, the car is unplugged, and another car is plugged in 60 s later
- **THEN** no limit is in force and the second car charges by itself

#### Scenario: Limit not reached
- **WHEN** a limit of 10000 Wh is at 4000 Wh and the car is unplugged
- **THEN** no limit is in force

#### Scenario: Unplugged during a power cut
- **WHEN** a limit was reached, power is lost, the car leaves, and Nova starts again
- **THEN** the limit ends after two readings without a vehicle

#### Scenario: Unplugged after a power cut
- **WHEN** a limit was reached, a power cut restarts Nova and the controller into its boot lock, and the car is unplugged an hour later
- **THEN** the limit ends after two readings without a vehicle, and the next car charges by itself

#### Scenario: Waiting for the car across a restart
- **WHEN** a limit of 10000 Wh is set with no vehicle connected and Nova restarts before the plug-in
- **THEN** the limit is still in force and counts from 0 Wh at the plug-in

#### Scenario: One reading without a vehicle
- **WHEN** a single reading shows no vehicle between readings that show one
- **THEN** the limit stays in force

### Requirement: A resume ends a reached limit
With the limit reached, a resume command, a short press that acts as a resume, a badge start, a Boost, and a change from mode Off to another mode SHALL end the limit first, then follow their own rules as if it had never been set. A refused one SHALL leave the limit reached. With the limit not reached, none of them SHALL change it.

#### Scenario: Resume without limit
- **WHEN** the limit was reached more than 30 s ago, every other gate is open, and the user sends resume
- **THEN** no limit is in force, `$FE` is sent without waiting for the resume dwell, and the charge goes on without a limit

#### Scenario: Short press
- **WHEN** the limit was reached more than 30 s ago and a short press arrives with every other gate open
- **THEN** the charge resumes and no limit is in force

#### Scenario: Resume too soon
- **WHEN** the limit was reached 10 s ago and the user sends resume
- **THEN** it is refused as "too soon" with 20 s left, and the limit stays reached

#### Scenario: Resume with another gate closed
- **WHEN** the limit is reached, the heartbeat is unavailable, and the user sends resume
- **THEN** it is refused with the closed gates and the limit stays reached

#### Scenario: Resume at night in mode Solar
- **WHEN** the limit was reached in mode Solar and the user sends resume with no surplus
- **THEN** the limit ends, and the charge waits for the sun as after any accepted resume

#### Scenario: Resume before the limit is reached
- **WHEN** a limit of 7200 s has 3600 s counted, the user pauses, then resumes
- **THEN** the limit is still in force with 3600 s counted

#### Scenario: Boost
- **WHEN** the limit was reached more than 30 s ago in mode Solar and the user starts a Boost with no surplus
- **THEN** no limit is in force and `$FE` is sent

#### Scenario: Restart by badge
- **WHEN** a session limit has ended charging and the driver makes an accepted badge start
- **THEN** the reached limit ends and the driver needs no separate Resume

#### Scenario: Badge stop before the limit
- **WHEN** a badge stops and restarts the same connection with 3600 s counted against a 7200 s limit
- **THEN** that limit remains with 3600 s counted

### Requirement: Removing or replacing a reached limit reopens its gate
When a reached limit is removed or replaced, the gate SHALL open and the charge SHALL resume by the rules of a pause by Nova: after the resume dwell, with every gate open, and with no user pause or external stop. Setting a limit of the same kind and unit as a reached limit by state of charge or range, with a target at or below it, SHALL be accepted and SHALL change nothing: the limit stays reached and the gate closed.

#### Scenario: Ten more kilowatt-hours
- **WHEN** a limit of 10000 Wh is reached and the user sets a new limit of 10000 Wh
- **THEN** the charge resumes by itself after the resume dwell and pauses again 10000 Wh later

#### Scenario: Removed while the user paused
- **WHEN** the limit is reached, the user then pauses the charge, and removes the limit
- **THEN** the charge stays paused by the user

#### Scenario: Same limit repeated after a retained value
- **WHEN** a limit of 80 % is reached, the broker replays a retained `80`, and an automation sets 80 % again
- **THEN** the command is accepted, the limit stays reached, and the charge stays paused

#### Scenario: Same limit repeated at a lower value
- **WHEN** a limit of 80 % is reached, a live `79` arrives, and 80 % is set again
- **THEN** the limit stays reached and no `$FE` is sent

#### Scenario: Lower target
- **WHEN** a limit of 80 % is reached and a limit of 70 % is set
- **THEN** the command is accepted, and the limit reached is still the one of 80 %

#### Scenario: Higher target
- **WHEN** a limit of 80 % is reached with 80 % known, and a limit of 90 % is set
- **THEN** the charge resumes by itself after the resume dwell, and pauses again at 90 %

### Requirement: The limit survives a restart
After a Nova restart or a power cut the limit SHALL still be in force, with a counted value at most 300 s of charging behind, plus what was delivered while Nova was not running. A reached limit SHALL stay reached once it is stored (`config`). The charge SHALL never start because of the restart.

#### Scenario: Power cut during the limit
- **WHEN** a limit of 7200 s has 5400 s counted, power is lost for an hour, and the same car is still connected
- **THEN** the limit is in force with 5100 to 5400 s counted

#### Scenario: Restart after the limit was reached
- **WHEN** the limit was reached 60 s ago and Nova restarts with the car connected
- **THEN** the charge stays paused with the gate "session limit reached"

#### Scenario: Saved meter behind the limit
- **WHEN** the limit was set at 8000 Wh of the session, and after a restart the saved session reads less than 8000 Wh, or was reset, or was unreadable
- **THEN** the limit counts again from the session's restored value, in full, and never blocks the charge by itself

### Requirement: Session limits write little to flash
A session limit SHALL cause at most one write of the user settings when it is set, one when it is reached and one when it ends, and none while it counts.

#### Scenario: Whole life of a limit
- **WHEN** a limit is set, counts for 7200 s, is reached, and the car is unplugged
- **THEN** exactly 3 user record writes happen because of it

#### Scenario: Limit changed every second
- **WHEN** a client sets a different limit every 1000 ms for 600000 ms
- **THEN** at most 21 user record writes happen

### Requirement: A vehicle limit needs its value to be set
Nova SHALL refuse a limit by state of charge or by range while that value, in that unit, is not available (`vehicle-data`), whatever the client, and SHALL leave the limit in force unchanged. Once set, the limit SHALL stay in force without its value.

#### Scenario: No state of charge
- **WHEN** a limit of 80 % is requested and no state of charge is available
- **THEN** it is refused as "vehicle value unavailable" and nothing changes

#### Scenario: Other unit
- **WHEN** the range is read in km and a limit of 200 mi is requested
- **THEN** it is refused as "vehicle value unavailable"

#### Scenario: Value lost after the limit was set
- **WHEN** a limit of 80 % is in force and the state of charge is no longer available
- **THEN** the limit stays in force and can still be removed

### Requirement: A vehicle limit is reached by a new live value of this plug-in
A limit by state of charge or range SHALL be reached when the last live number in range, in the limit's unit, received later than the control turn that first knows the vehicle present, is at or above the target. A live message that only repeats the last number known before SHALL NOT count, until a different one arrives. A retained, unreadable or out-of-range message SHALL neither reach a limit nor cancel an earlier live number. No other value SHALL reach it.

#### Scenario: Eighty percent
- **WHEN** a charge runs with a limit of 80 % and a live `80` arrives
- **THEN** the gate "session limit reached" closes in the next control turn and `$FS` is the next control frame

#### Scenario: Just below
- **WHEN** a charge runs with a limit of 80 % and a live `79.9` arrives
- **THEN** the charge goes on

#### Scenario: Already above
- **WHEN** a live `62`, different from the value known at the plug-in, arrived since then, and a limit of 50 % is set
- **THEN** the limit is reached at once

#### Scenario: Retained value
- **WHEN** a limit of 80 % is in force and the broker replays a retained `90`
- **THEN** the limit is not reached and the charge goes on

#### Scenario: Value from before the plug-in
- **WHEN** a live `90` arrived with no vehicle connected, a limit of 80 % is set, and a vehicle is plugged in
- **THEN** the limit is not reached by that message

#### Scenario: Old value sent again
- **WHEN** the last value is 90 from yesterday, the car comes home at 40 %, a limit of 80 % is set, and a live `90` arrives
- **THEN** the charge goes on, and the limit is reached later by a live `40` followed by a live `80`

#### Scenario: Reconnection
- **WHEN** a live `62` arrived since the plug-in, the MQTT session is lost, a retained `62` arrives at the reconnection, and a limit of 50 % is set
- **THEN** the limit is reached at once

#### Scenario: Message before presence is known
- **WHEN** Nova starts with the car connected and a live `90` arrives before it knows that a car is there, with a limit of 80 % in force
- **THEN** the limit is not reached by that message, nor by another `90`

#### Scenario: Unit changed under a limit
- **WHEN** a limit of 300 km is in force, the installer changes the unit to miles, and a live `400` arrives
- **THEN** the limit is not reached and stays in force until it is removed or the car is unplugged

#### Scenario: Resume after the limit
- **WHEN** a limit of 80 % was reached more than 30 s ago, every other gate is open, and the user sends resume
- **THEN** no limit is in force, the charge goes on, and later messages above 80 do not pause it

#### Scenario: Next car
- **WHEN** a limit of 80 % was reached, the car is unplugged and another is plugged in
- **THEN** no limit is in force and the second car charges

### Requirement: A vehicle limit does not pass to another car after a power cut
A limit by state of charge or range that was reached, or set with a vehicle connected, SHALL end at the first known absence of the vehicle after a start of Nova. One set with no vehicle connected SHALL wait for the next plug-in.

#### Scenario: Car gone during the cut
- **WHEN** a limit of 80 % is set with the car connected, power is lost, the car leaves, and Nova starts again
- **THEN** the limit ends after two readings without a vehicle, and the next car charges without a limit

#### Scenario: Set before the car
- **WHEN** a limit of 80 % is set with no vehicle connected and Nova restarts before the plug-in
- **THEN** the limit is still in force at the plug-in
