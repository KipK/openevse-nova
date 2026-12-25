# Spec Delta

## MODIFIED Requirements

### Requirement: One session limit at a time
Nova SHALL accept a session limit as a charging time of 300 to 86400 s, an energy of 1000 to 200000 Wh, a state of charge of 1 to 100 %, or a range of 10 to 1000 km or mi, and SHALL refuse any other value with its bounds. Setting one SHALL replace the one in force, reached or not. It SHALL be accepted in every mode, during a pause, and with no vehicle connected. Setting or removing one SHALL end no user pause and no external stop.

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

## ADDED Requirements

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

### Requirement: A vehicle limit is reached by one live message of this plug-in
A limit by state of charge or range SHALL be reached when one live message, received since the vehicle was plugged in or since Nova started with it plugged in, gives a value at or above the target in the limit's unit. No other value SHALL reach it. Once reached, it SHALL follow every rule of a reached session limit.

#### Scenario: Eighty percent
- **WHEN** a charge runs with a limit of 80 % and a live `80` arrives
- **THEN** the gate "session limit reached" closes in the next control turn and `$FS` is the next control frame

#### Scenario: Just below
- **WHEN** a charge runs with a limit of 80 % and a live `79.9` arrives
- **THEN** the charge goes on

#### Scenario: Already above
- **WHEN** a live `62` arrived since the plug-in and a limit of 50 % is set
- **THEN** the limit is reached at once

#### Scenario: Retained value
- **WHEN** a limit of 80 % is in force and the broker replays a retained `90`
- **THEN** the limit is not reached and the charge goes on

#### Scenario: Value from before the plug-in
- **WHEN** a live `90` arrived with no vehicle connected, a limit of 80 % is set, and a vehicle is plugged in
- **THEN** the limit is not reached until a live message at or above 80 arrives

#### Scenario: Unit changed under a limit
- **WHEN** a limit of 300 km is in force, the installer changes the unit to miles, and a live `400` arrives
- **THEN** the limit is not reached and stays in force until it is removed or the car is unplugged

#### Scenario: Resume after the limit
- **WHEN** a limit of 80 % was reached more than 30 s ago, every other gate is open, and the user sends resume
- **THEN** no limit is in force, the charge goes on, and later messages above 80 do not pause it

#### Scenario: Next car
- **WHEN** a limit of 80 % was reached, the car is unplugged and another is plugged in
- **THEN** no limit is in force and the second car charges
