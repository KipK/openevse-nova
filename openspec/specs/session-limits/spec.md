# session-limits Specification

## Purpose

Defines the session limit: a charging time or an energy after which Nova pauses the current charge, how it counts, what ends it, and what remains of it after a restart. It is a convenience, not a protection.

## Requirements

### Requirement: One session limit at a time
Nova SHALL accept a session limit as a charging time of 300 to 86400 s or an energy of 1000 to 200000 Wh, and SHALL refuse any other value with its bounds. Setting one SHALL replace the one in force, reached or not. It SHALL be accepted in every mode, during a pause, and with no vehicle connected. Setting or removing one SHALL end no user pause and no external stop.

#### Scenario: Energy replaces time
- **WHEN** a limit of 7200 s is in force with 1800 s counted, and a limit of 10000 Wh is set
- **THEN** the only limit is 10000 Wh with 0 Wh counted

#### Scenario: Out of range
- **WHEN** a limit of 200 s or of 250000 Wh is requested
- **THEN** it is refused with its bounds and the limit in force is unchanged

#### Scenario: Set during a user pause
- **WHEN** the user paused the charge and sets a limit of 7200 s
- **THEN** the limit is accepted and the user pause stays

### Requirement: The limit counts charging from when it is set
The limit SHALL count the energy and the charging time of the session, by the rules of `energy-meter`, from the moment it is set. Set with no vehicle connected, it SHALL count from the next plug-in. Pauses, and charging that Nova cannot read, SHALL NOT count.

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
With the limit reached, a resume command, a short press that acts as a resume, a Boost, and a change from mode Off to another mode SHALL end the limit first, then follow their own rules as if it had never been set. A refused one SHALL leave the limit reached. With the limit not reached, none of them SHALL change it.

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

### Requirement: Removing or replacing a reached limit reopens its gate
When a reached limit is removed or replaced, the gate SHALL open and the charge SHALL resume by the rules of a pause by Nova: after the resume dwell, with every gate open, and with no user pause or external stop.

#### Scenario: Ten more kilowatt-hours
- **WHEN** a limit of 10000 Wh is reached and the user sets a new limit of 10000 Wh
- **THEN** the charge resumes by itself after the resume dwell and pauses again 10000 Wh later

#### Scenario: Removed while the user paused
- **WHEN** the limit is reached, the user then pauses the charge, and removes the limit
- **THEN** the charge stays paused by the user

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
