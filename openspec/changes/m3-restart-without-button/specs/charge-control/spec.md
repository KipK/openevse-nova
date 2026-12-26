## ADDED Requirements

### Requirement: A controller without a front button is recognised
Nova SHALL take the front button as absent only when, in the current sync generation, a controller of generation 8 or later answered `$FF B 0` with a `$NK` carrying the matching sequence id. It SHALL NOT take it as absent after a timeout, a `$NK` without a sequence id, a refused `$GE`, a flag that does not follow, or with an unknown version. An absent button SHALL be reported as not owned and SHALL NOT give the "controller button not under Nova control" warning.

#### Scenario: Wi-Fi build of 9.x
- **WHEN** a controller `9.0.0.legacy` answers `$FF B 0` with `$NK` and the matching sequence id
- **THEN** the button is absent, `button_owned` is false and no warning is emitted

#### Scenario: Reply lost
- **WHEN** `$FF B 0` gets no answer and `$GE` still shows the button enabled
- **THEN** the button is not absent, and the rules for a button that Nova does not own apply

#### Scenario: Button that stays with the controller
- **WHEN** `$FF B 0` is answered `$OK` three times and `$GE` still shows the button enabled
- **THEN** the button is not absent and the warning is emitted

#### Scenario: Old or unknown version
- **WHEN** a controller `7.1.3`, or one with a version that Nova cannot read, refuses `$FF B 0`
- **THEN** the button is not absent

#### Scenario: Controller replaced or restarted
- **WHEN** the controller restarts after its button was found absent
- **THEN** the button is not absent until the command is refused again in the new sync generation

### Requirement: No local wake without a button
While the button is absent, a controller that reports an active state on its own during a user pause SHALL NOT end that pause: `$FS` SHALL be sent again within 1000 ms, as with a button that Nova owns.

#### Scenario: Wake during a user pause
- **WHEN** the button is absent, the user paused the charge and the controller reports state 0x03 on its own
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

## MODIFIED Requirements

### Requirement: Only a confirmed gate pause may be handed over
Nova's charging core SHALL offer its pause for a hand-over only while the link is up, a fresh reading shows the controller sleeping with its boot lock released, Nova itself paused it for a closed gate (the dwell after it included), Nova owns the button or the button is absent, and a state reading received after the controller accepted Nova's latest `$FS` showed it sleeping. It SHALL NOT offer it during an external stop, a user pause, mode Off or a pending resume.

#### Scenario: External stop latched before the gate closed
- **WHEN** the controller was stopped locally, a gate then closes, and Nova's `$FS` is accepted by the sleeping controller
- **THEN** the pause is never offered for a hand-over

#### Scenario: Taken-over pause not yet confirmed
- **WHEN** Nova took over a pause from the previous run and the controller has not yet accepted a `$FS` of this run
- **THEN** the pause is not offered for a hand-over

#### Scenario: Second crash before the taken-over pause is confirmed
- **WHEN** a boot took over a pause and the unit panics again before the controller accepted a `$FS` of that boot and a reading followed
- **THEN** the next boot finds no note and reports "paused externally"

#### Scenario: No note for an external stop after a refused resume
- **WHEN** the controller sleeps for an external stop, the controller refuses the user's resume (`$NK`), and a held Nova upload's `$FS` reaches the sleeping controller and the unit restarts before the next state reading
- **THEN** there is no note, and the new image reports the sleeping controller as "paused externally"

#### Scenario: Pause before the boot lock is released
- **WHEN** the controller rebooted, a gate has stayed closed since, and Nova's `$FS` is accepted and confirmed while the readings still show the boot lock
- **THEN** the pause is not offered for a hand-over

#### Scenario: Restart on a controller without a button
- **WHEN** the button is absent, load shedding paused the charge, the pause is confirmed, Nova restarts, and load shedding then allows 16000 mA
- **THEN** the status is "paused by Nova" from the first reading on, and one `$FE` is sent after the minimum off time and the dwell, without a user resume

#### Scenario: Restart before the button is known
- **WHEN** a gate pause is in force and `$FF B 0` has not been answered yet in this sync generation
- **THEN** the pause is not offered for a hand-over

#### Scenario: Button present and not owned
- **WHEN** the controller keeps its button and Nova restarts during a gate pause
- **THEN** there is no hand-over, and the new run reports "paused externally"

#### Scenario: User pause on a controller without a button
- **WHEN** the button is absent, the user paused the charge and Nova restarts
- **THEN** the new run reports "paused externally" and sends no `$FE` until a resume

### Requirement: The boot lock does not outlast a wait
When Nova pauses a controller that shows its boot lock, and the only closed gates are a reached session limit or a wait for the sun or the schedule, with no user pause and no external stop, and the button owned by Nova or absent, Nova SHALL ask for the release of the lock while the controller sleeps, once the minimum off time has passed. A controller whose delay timer is enabled SHALL keep its lock. This SHALL NOT be the end of the pause nor a start: `$FE` SHALL follow only by the resume rules. In every other case the lock SHALL stay.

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
