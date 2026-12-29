# config Delta Specification

## ADDED Requirements

### Requirement: A restore has one owner and a durable charge inhibit
Nova SHALL serialize restore with settings, reset (including physical recovery), restart and firmware update, keeping Off and every permission gate in force. A conflicting operation SHALL be refused without queuing. Restore SHALL NOT commission, change controller or connection settings or grant access. An accepted restore SHALL keep running independently of the client. An interrupted restore SHALL never allow charging on a partial configuration.

#### Scenario: Commands and resets compete
- **WHEN** a physical reset, HTTP reset, restart, OTA, settings change or MQTT start competes with an admitted restore
- **THEN** no competing request takes effect, even later, and Off remains effective

#### Scenario: Client goes away
- **WHEN** the request body is incomplete, Nova observes cancellation before admission, or the client disappears after admission
- **THEN** the first two cases write nothing and the admitted restore continues to completion or persistent recovery

#### Scenario: Vehicle or link changes during a restore
- **WHEN** a vehicle is detected or the controller link is lost between writes
- **THEN** the charger stays Off, no resume is requested and no partial set becomes eligible for charging

#### Scenario: Controller restarts during restore
- **WHEN** the controller restarts between record writes
- **THEN** resynchronization retains Off and the restore hold, and no restart of the controller authorizes charge

### Requirement: Recover a complete set or stay inhibited
At every cut Nova SHALL recover the original set, the complete new set in Off, or an explicit interrupted state in Off. In that state Nova SHALL refuse commissioning, ordinary settings, firmware updates and every attempt to start, preserve installer access and the target circuit checks, and permit a complete validated retry or a new authorized factory reset, including physical recovery.

#### Scenario: Cut or failure between records
- **WHEN** power or a write fails after one new source record is stored but before the full set is committed
- **THEN** after restart the interrupted state is visible, the user cannot start by changing mode, and a valid retry can finish without losing the target circuit checks

#### Scenario: Pending restore is distinct from a missing installer record
- **WHEN** a recognized restore marker is read on boot and an installer submits new limits followed by a complete retry for the original circuit
- **THEN** Nova refuses the limits change, retains the commissioned identity solely for the retry and checks the retry against the saved circuit while charging remains inhibited

#### Scenario: No file after interruption
- **WHEN** a fresh authorized factory reset is requested on a healthy unit in interrupted recovery
- **THEN** it follows the normal safe erase order, requires commissioning again and never opens charging on the partial set

### Requirement: Restore restarts in Off
After success Nova SHALL restart with the restored settings, target credentials and access policy, no inherited sample or temporary power limit and no automatic change out of Off.

#### Scenario: Completed restore
- **WHEN** a restore of different settings succeeds and Nova starts again
- **THEN** the complete file reads back, Off remains selected, no source inherits an old sample, and the original broker address, passwords, input verifier, badge rules, history, energy totals and installer maximum are unchanged
