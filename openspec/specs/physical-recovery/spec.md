# physical-recovery Specification

## Purpose

Recover local network access or deliberately erase a unit whose installer password has been lost, using the button on its Wi-Fi board.

## Requirements

### Requirement: Only a deliberate gesture on the board counts
On a supported classic ESP32 Wi-Fi board Nova SHALL read GPIO0 only after startup, ignore it until released, and require 50 ms of stable input for each transition. Durations SHALL use monotonic time between debounced edges. A gap over 500 ms between samples, a failed read or a restart SHALL cancel the gesture and require a new stable release. Neither the controller button nor any production network input SHALL contribute a gesture.

#### Scenario: Held at startup
- **WHEN** Nova first samples a pressed button and sees a release 12 s later
- **THEN** nothing is armed and no action is taken

#### Scenario: Bounce or sampling interrupted
- **WHEN** a release lasts 40 ms during a hold, then sampling stalls for 501 ms
- **THEN** the bounce does not split the hold, the stall cancels it and releasing afterwards does nothing

#### Scenario: Other inputs
- **WHEN** a controller button event, badge tap or network request arrives during a hold
- **THEN** the usual policy for that input applies and it cannot complete or confirm the gesture

### Requirement: Release selects exactly one action
A release after at least 2 s and less than 10 s SHALL request a temporary access point. A release after at least 10 s and less than 20 s SHALL only arm a reset. Other holds SHALL have no effect. Once armed, only a new press held for at least 2 s and less than 5 s and released before 15 s from arming SHALL request a reset. Any other second press or expiry SHALL cancel the selection without starting an access point. A press spanning expiry SHALL be consumed until release.

#### Scenario: Access at the lower boundary
- **WHEN** the button is released after 1999 ms and later after 2000 ms
- **THEN** only the second hold requests the access point

#### Scenario: No action on crossing a threshold
- **WHEN** the button stays pressed for 10 s and is released, then held again for 2 s and released 8 s after arming
- **THEN** one reset is requested on the last release and no access point was requested

#### Scenario: Stuck or late
- **WHEN** the first hold reaches 20 s, the second hold reaches 5 s or the second release is exactly 15 s after arming
- **THEN** neither action runs and a full new gesture is needed

### Requirement: A physical reset requires an unplugged charger
On confirmation Nova SHALL start a reset without a PIN only with writable storage, the controller link up, and a current reading in state A or asleep, without vehicle, closed relay, boot lock or fault. It SHALL refuse, without queuing, during another reset, a firmware update, a pending restart or an installer command to the controller.

#### Scenario: A vehicle or an unknown state
- **WHEN** confirmation arrives while charging, sleeping with a vehicle, with a closed relay, in fault, with the link down or with a stale reading
- **THEN** there is no Off request, erase or restart from the gesture

#### Scenario: Operation already running
- **WHEN** an upload, a pending restart, an installer command to the controller or another reset runs on confirmation
- **THEN** that operation continues and no reset runs even when it finishes

#### Scenario: Credentials lost
- **WHEN** the installer credentials are unreadable or missing on a commissioned unit and the gesture is confirmed at rest without a vehicle
- **THEN** the reset runs, and the first claim opens only once every record is erased

#### Scenario: Storage that cannot be erased
- **WHEN** the configuration storage is read-only
- **THEN** the gesture erases nothing

### Requirement: A physical erase requires a new reading
Nova SHALL then apply Off and, within 10000 ms of its reply, obtain the confirmed pause and a reading requested after that reply that shows state A or asleep, without vehicle, closed relay, boot lock or fault. A vehicle, a fault, a lost link, a failed command or the timeout SHALL end the reset without erasing, and an Off already applied SHALL stay.

#### Scenario: Link lost after Off
- **WHEN** Off succeeds but the link goes down, a vehicle is detected or only a reading requested before Off arrives
- **THEN** nothing is erased, other commands are accepted again by the deadline and Off stays applied

### Requirement: One ordered factory reset
Once approved, the physical reset SHALL use the same command latch, erase order, retries, warnings and restart holds as the HTTP factory reset; with lost credentials, which that reset refuses, the erase order of "A reset with lost credentials erases the installer record last" applies. It SHALL grant no session and SHALL never reveal or replace the password in isolation.

#### Scenario: Forgotten password
- **WHEN** the unit is unplugged, pause is confirmed, the fresh check passes and all erases succeed
- **THEN** after restart the unit requires first setup, former credentials, badges and HTTP input token do not work, energy and history are cleared and no charge is requested before commissioning

#### Scenario: Interrupted erase
- **WHEN** the credentials are readable and power fails after Off is stored and before installer settings are erased
- **THEN** after restart the commissioned unit remains claimed in Off and no gesture resumes

#### Scenario: Interrupted erase with lost credentials
- **WHEN** power fails after Off is stored and before the last record is erased
- **THEN** after restart the unit is in "recovery required" and in Off, and no gesture resumes

#### Scenario: Remote request during confirmation
- **WHEN** an HTTP factory reset arrives without a PIN while the physical reset is armed
- **THEN** it is refused and no erase begins
