## MODIFIED Requirements

### Requirement: The boot lock does not outlast a wait
When Nova pauses a controller that shows its boot lock, only for RFID, a reached session limit or a wait for the sun or the schedule, with no user pause, no external stop and a button that Nova owns or that is absent, Nova SHALL ask for the release of the lock while the controller sleeps, once the minimum off time has passed. A controller whose delay timer is enabled SHALL keep its lock. The pause SHALL go on: `$FE` SHALL follow only by the resume rules. In every other case the lock SHALL stay.

#### Scenario: Power cut with a limit reached
- **WHEN** power returns with a session limit reached, and the controller starts in state 0x00 with its boot lock
- **THEN** `$FS` is sent, then `$SB` once state 0xFE is read and the minimum off time has passed, no `$FE` is sent, and the vehicle is reported connected or not

#### Scenario: Any other gate
- **WHEN** a session limit is reached and the installer record is unreadable, a firmware update holds the charge, the fault reading is stale, or load shedding allows less than 6000 mA
- **THEN** no `$SB` is sent while that gate is closed

#### Scenario: Delay timer enabled on the controller
- **WHEN** power returns with a session limit reached, and the controller boots in 0x00 with its lock and its delay timer enabled, inside its time window
- **THEN** `$FS` is sent, no `$SB` is sent, the controller stays asleep, and a resume starts the charge

#### Scenario: External stop under the lock
- **WHEN** an external stop is latched on a controller that shows its boot lock
- **THEN** no `$SB` is sent until a resume decision

#### Scenario: Controller that wakes after the release
- **WHEN** the lock was released during a wait and the controller reports state 0x02 or 0x03 on its own
- **THEN** `$FS` is sent again within 1000 ms

#### Scenario: Second press after the release
- **WHEN** a short press ended a user pause at night in mode Solar on a locked controller, the lock is then released, and a second press follows
- **THEN** the status is a user pause, as without the release, and the morning sun starts nothing

#### Scenario: Power cut before a slot
- **WHEN** power returns at 14:00 in mode Scheduled with a slot at 22:00, and the controller starts with its boot lock
- **THEN** `$FS`, then `$SB` are sent, no `$FE` is sent before 22:00, and an unplug in the afternoon is seen

#### Scenario: Power cut before a slot without a button
- **WHEN** the button is absent, power returns at 14:00 in mode Scheduled with a slot at 22:00, and the controller starts with its boot lock
- **THEN** `$FS`, then `$SB` are sent, and no `$FE` is sent before 22:00

#### Scenario: Button present and not owned during a wait
- **WHEN** the controller has a button that Nova does not own, and power returns in mode Scheduled before a slot
- **THEN** no `$SB` is sent before the resume

#### Scenario: Power returns with RFID required
- **WHEN** Nova pauses a locked controller for RFID alone or alongside a schedule wait, with an absent button and no delay timer
- **THEN** after confirmed sleep and the minimum off time the usual sleeping release allows vehicle detection, with no wake or grant

#### Scenario: A second protection
- **WHEN** RFID and a load shedding stop both hold the locked controller
- **THEN** Nova keeps the boot lock

## ADDED Requirements

### Requirement: Access and Resume are decided together
Nova SHALL apply a badge start or an eligible remote Resume together with any new permission, or refuse both. A badge start SHALL count as an explicit resume decision, including after a user pause or external stop, and SHALL respect the selected mode without starting Boost. Off, a disabled controller, a reset hold or a blocking protection SHALL prevent a start. Revocation SHALL take effect in the same control turn, including during a start.

#### Scenario: Reached limit
- **WHEN** a limit has been reached in Normal and an eligible badge starts charging again
- **THEN** the reached limit ends and the driver needs no additional command

#### Scenario: Offline start after a pause
- **WHEN** a connected car in Normal is paused by the user or externally, the minimum off time has elapsed, all other conditions allow charging and a valid start tap arrives
- **THEN** the pause ends and Nova requests a start without waiting for automatic resume dwell or any network command

#### Scenario: Refused local start
- **WHEN** a badge is presented to start in Off, during a factory reset or with a controller fault
- **THEN** no new permission is stored, no limit is cleared and no start is queued

#### Scenario: Reset takes priority
- **WHEN** a factory reset takes the command latch before a badge wake has been sent
- **THEN** the pending wake is cancelled and no later tap starts the charge during the reset

#### Scenario: Remote Resume refused
- **WHEN** an eligible LAN client resumes a connected car with a reached limit during minimum off time or in Off
- **THEN** the command is refused, the limit remains and no grant survives

#### Scenario: Remote Resume at night
- **WHEN** remote start is enabled, a connected car has reached its limit in Solar and a permitted Resume arrives after minimum off time without sun
- **THEN** the limit ends, permission is granted and the charge waits for sun

#### Scenario: Revoked during start
- **WHEN** the granting badge is removed from the list before a pending wake is sent
- **THEN** the target becomes pause and no wake is sent

#### Scenario: Controller already charging
- **WHEN** Nova restarts with RFID required and finds a charging controller after sync
- **THEN** the normal pause path requests sleep and a new badge start still respects the minimum off time

### Requirement: A badge restart respects minimum off time
Nova SHALL defer an otherwise permitted badge start during the 30000 ms minimum off time until that time ends, as for a start from Off. No further tap SHALL be needed. A badge stop SHALL cancel any pending start and close the RFID gate immediately. If the wake was already sent, the normal pause path SHALL request sleep again.

#### Scenario: Stop and restart
- **WHEN** a badge stops charging at t = 0 and requests a restart at t = 10000 ms in Normal with no other impediment
- **THEN** no wake is sent before t = 30000 ms and the car starts then without a third tap

#### Scenario: Cancel a deferred start
- **WHEN** the driver taps to stop before the deferred wake
- **THEN** the pending decision and permission are cleared and no wake is sent when the timer expires
