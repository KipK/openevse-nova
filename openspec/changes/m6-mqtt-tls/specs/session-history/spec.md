## MODIFIED Requirements

### Requirement: The history survives restarts and power cuts
Nova SHALL store a listed session only once a meter record built after its close is stored, and SHALL restore the 50 newest stored sessions at boot. A session SHALL never be stored twice. A damaged or half-written session SHALL be left out without losing the others. The history SHALL use only the first two sectors of the data partition, and SHALL erase none of them at boot.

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
