## MODIFIED Requirements

### Requirement: A pause of Nova's own leaves a hand-over note
While the charging core offers its pause for a hand-over (`charge-control`, "Nova hands over only a confirmed gate pause"), the firmware SHALL keep the hand-over note set in RTC slow memory, whatever restart may follow. It SHALL clear the note in the same step as the input that ends the offer, before it sends any frame or answers any command. The note SHALL cost no flash write.

#### Scenario: Update with the controller held by the update only
- **WHEN** a held Nova upload completes, the controller sleeps with a vehicle in state B only because of the update gate, and the unit restarts into the new image
- **THEN** the new image reports "paused by Nova", sends no `$FE` within 30000 ms of its start nor before every gate has stayed open for the resume dwell, then sends one `$FE`, and the vehicle charges

#### Scenario: Update with no vehicle
- **WHEN** a held Nova upload completes with the controller asleep in state A
- **THEN** the new image wakes the controller with one `$FE` after the minimum off time and the dwell, and the controller reports state 0x01

#### Scenario: User paused during the upload
- **WHEN** the user paused the charge during a held upload that then completes
- **THEN** there is no note, and the new image reports the sleeping controller as "paused by Nova (user pause)" and sends no `$FE` until a resume

#### Scenario: Link down at the restart
- **WHEN** the link is down when the unit restarts after a switch
- **THEN** there is no note, and the new image holds a sleeping controller as a user pause

#### Scenario: Installer restart after the switch
- **WHEN** an installer restart is requested after the switch of a held Nova upload and before the switch's own restart
- **THEN** that restart waits as an unattended restart, and the note follows the same rule as for the switch's own restart

#### Scenario: Crash during an upload
- **WHEN** the firmware panics during a held upload while the controller sleeps only because of the update gate, confirmed by a reading, and `otadata` is not yet written
- **THEN** the next boot finds a valid note, reports "paused by Nova", or "disconnected" without a vehicle, and sends one `$FE` after the minimum off time and the dwell

#### Scenario: Button not owned at the restart
- **WHEN** a held Nova upload completes while the controller sleeps for the update gate only, and the controller has a button that Nova does not own
- **THEN** there is no note, and the new image reports the sleeping controller as "paused by Nova (user pause)"

#### Scenario: Update on a controller without a button
- **WHEN** a held Nova upload completes while the controller, whose button is absent, sleeps for the update gate only
- **THEN** the new image reports "paused by Nova" and sends one `$FE` after the minimum off time and the dwell

#### Scenario: Foreign-confirmed switch leaves no note
- **WHEN** an upload with `confirm=foreign-image` switches and the unit restarts
- **THEN** the note is cleared before `otadata` is written, and stays clear

#### Scenario: Installer restart during a load shedding stop
- **WHEN** an installer restarts the unit during a load shedding stop confirmed by the controller
- **THEN** the next boot logs a valid note, and the charge resumes without a user once shedding allows it

#### Scenario: Panic during a load shedding stop
- **WHEN** the firmware panics on either core during a load shedding stop confirmed by the controller
- **THEN** the next boot logs a valid note, and the charge resumes without a user once shedding allows it

#### Scenario: Control loop hung during a load shedding stop
- **WHEN** the control loop stops making progress during a load shedding stop and the watchdog resets the unit
- **THEN** the next boot logs a valid note

#### Scenario: User pause just before a crash
- **WHEN** a pause command is answered 200 during a load shedding stop and the firmware panics right after
- **THEN** the next boot finds no note and reports "paused by Nova (user pause)"
