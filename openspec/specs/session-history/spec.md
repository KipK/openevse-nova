# session-history Specification

## Purpose

Keep a short list of the last charging sessions, without any effect on the charge.

## Requirements

### Requirement: Closed sessions enter the history
When the meter closes a session of at least 100 Wh, Nova SHALL add it at once to a list of the 50 newest sessions, in the order they closed, with its plug-in date, its charging time in s and its energy in Wh rounded down. A smaller session SHALL NOT be listed. A reset or an import of the energy counter SHALL leave the listed sessions unchanged.

#### Scenario: Charge with a pause
- **WHEN** a vehicle charges 1800 s, pauses 600 s, charges 1200 s, takes 6500 Wh and is unplugged
- **THEN** the newest session has 3000 s and 6500 Wh

#### Scenario: Faulty plug
- **WHEN** a faulty pilot opens and closes sessions of 0 Wh and 99 Wh for 1 h, then one of 100 Wh
- **THEN** only the session of 100 Wh is listed

#### Scenario: Next vehicle in the same snapshot
- **WHEN** one snapshot of the meter closes a session of 5000 Wh and opens the next one
- **THEN** the session of 5000 Wh is listed and the open session starts at 0

#### Scenario: More than 50 sessions
- **WHEN** 51 sessions of at least 100 Wh have closed
- **THEN** the list holds the 50 newest ones

#### Scenario: Counter reset during a session
- **WHEN** an installer resets the energy counter at 7000 Wh of a session, which then takes 2000 Wh and closes
- **THEN** the earlier sessions stay and this one is listed with 2000 Wh

### Requirement: A session has the date of its plug-in
The date of a session SHALL be the UTC time at which Nova saw it open. If the clock was not set then, Nova SHALL work the date out when the clock is set before the session closes and before a restart. A date already known SHALL NOT change, and SHALL be saved with the next save of the open session. A reset or an import of the energy counter SHALL keep it. A date alone SHALL NOT cause a save. Otherwise the date SHALL be unknown.

#### Scenario: Clock set after the plug-in
- **WHEN** a session opens with no clock and the clock is set to 10:05:00 UTC, 300 s later
- **THEN** the date of the session is 10:00:00 UTC

#### Scenario: Restart during a session
- **WHEN** Nova saves an open session dated 10:00:00 UTC, restarts with the vehicle plugged in, and the session closes later
- **THEN** one session is listed, with that date and the energy counted before and after the restart

#### Scenario: Clock never set before a restart
- **WHEN** Nova restarts during a session that has no date
- **THEN** the session is listed with an unknown date

#### Scenario: Clock moved back
- **WHEN** the clock is corrected by 1 h backwards between two sessions
- **THEN** the later session is still the first of the list

### Requirement: The history survives restarts and power cuts
Nova SHALL store a listed session only once a meter record built after its close is stored, and SHALL restore the 50 newest stored sessions at boot. A session SHALL never be stored twice. A damaged or half-written session SHALL be left out without losing the others. Nova SHALL use only the first two sectors of its unused data partition, and SHALL erase none of them at boot.

#### Scenario: Update
- **WHEN** 60 sessions were stored and Nova is updated
- **THEN** the 50 newest ones are listed with the same values

#### Scenario: Power cut before the meter save
- **WHEN** power is lost after an unplug and before the next meter save, and Nova starts without a vehicle
- **THEN** the session closes with the values of its last save, and is listed once if they reach 100 Wh

#### Scenario: Import around an unplug
- **WHEN** an import of the counter is staged before a session closes and stored after it, and power is lost before the next meter save
- **THEN** the session is listed once

#### Scenario: Write that landed but was reported failed
- **WHEN** the write of a session reaches the flash, is reported failed and is tried again
- **THEN** the session is listed once after a restart

#### Scenario: Power cut after the meter save
- **WHEN** power is lost after the meter saved the close and before the session was stored
- **THEN** that session is missing and every earlier one is listed

#### Scenario: Power cut at any point of a write or an erase
- **WHEN** power is lost during the write of a session or the erase of the older sector
- **THEN** the stored sessions before it, up to 50, are listed and new ones can be stored

#### Scenario: Partition with other data
- **WHEN** the partition holds a file system of the upstream firmware
- **THEN** the list starts empty, and the first session is stored after an erase of the first sector only

### Requirement: The history never holds up the charger
The history SHALL NOT change a charge, a pause, a limit, a command or the times of the meter saves. A write or an erase of the history SHALL start only when no setting, mode or meter save is due, one flash operation at a time. A failed write SHALL keep the session in the list, SHALL be tried again after a later meter store, and SHALL have no other effect.

#### Scenario: Off while sessions wait
- **WHEN** mode Off is commanded while two sessions wait to be stored
- **THEN** mode Off is stored before the next of them

#### Scenario: History cannot be written
- **WHEN** every write of the history fails
- **THEN** charging, settings and meter saves go on as before, and the sessions of this run stay listed until the restart

#### Scenario: No data partition
- **WHEN** the partition table has no usable data partition
- **THEN** Nova starts and charges normally, and the list holds the sessions since the start

#### Scenario: Restart asked after an unplug
- **WHEN** a restart is asked 10 s after a session closed, with no user write pending and storage at its usual speed
- **THEN** the session is stored before the restart, within the existing 2000 ms limit of a restart

#### Scenario: Restart with little time left
- **WHEN** a restart was asked, a session waits to be stored and less than 1400 ms of the 2000 ms are left
- **THEN** no flash operation of the history starts

#### Scenario: Off during the last write before a restart
- **WHEN** a restart was asked, a write of the history starts with 1400 ms left and mode Off is commanded during it
- **THEN** mode Off is stored before the restart

#### Scenario: Data partition that cannot be read at boot
- **WHEN** the two sectors cannot be read at boot
- **THEN** the list holds the sessions since the start, and nothing is written to the two sectors except by a factory reset

### Requirement: A factory reset clears the history
A factory reset SHALL erase the stored sessions and empty the list after mode Off is stored and before the energy meter is erased. A sector that cannot be erased in 3 tries SHALL be logged and skipped. No session SHALL enter the list from the start of the reset to the restart. Nothing else SHALL clear the history.

#### Scenario: New owner
- **WHEN** a unit with 20 stored sessions is reset to factory settings and commissioned again
- **THEN** its history is empty and none of the 20 sessions comes back

#### Scenario: History that cannot be erased
- **WHEN** every erase of the history fails during a factory reset
- **THEN** the reset goes on with the energy meter and completes
