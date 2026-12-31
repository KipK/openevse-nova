## ADDED Requirements

### Requirement: A charger that its vehicle left is reported free at once
With the vehicle known to be absent and every gate open, a pause that only waits for the resume dwell, the minimum off time or the wake of the controller SHALL be reported as disconnected. No resume time SHALL then be given. An unknown vehicle presence, or a controller under its boot lock, SHALL change nothing.

#### Scenario: Unplugged after a reached limit
- **WHEN** a session limit paused the charge and the vehicle is unplugged
- **THEN** the status is "disconnected" once the limit has ended, while the controller still sleeps, and the pause can still be handed over to the next Nova start

#### Scenario: Unplugged in mode Off or during a user pause
- **WHEN** the vehicle is unplugged in mode Off or during a user pause
- **THEN** the status stays "paused by Nova" with that cause

#### Scenario: Vehicle not seen under the boot lock
- **WHEN** the controller sleeps under its boot lock with a vehicle plugged in, and every gate is open
- **THEN** the status is "paused by Nova" until the controller wakes

## MODIFIED Requirements

### Requirement: The cause of a pause is reported
A controller held only by the minimum off time SHALL be reported as paused by Nova for that cause, with the time the hold ends. From an accepted `$FE` until the next state reading, a sleeping controller SHALL be reported as paused by Nova (resuming). A sleeping controller SHALL always be reported as paused by Nova, except as "A charger that its vehicle left is reported free at once" says.

#### Scenario: Power restore with the boot lock
- **WHEN** Nova and the controller start together, the controller in state 0x00 with its boot lock, every gate open
- **THEN** the status is "paused by Nova (minimum off time)" with a resume time 30000 ms after Nova's start, and `$SB` is sent at that time, not before

#### Scenario: Cancelled resume leaves a pause of Nova
- **WHEN** the user resumed, and a closing gate cancelled the resume before `$FE` was sent
- **THEN** once the gate reopens the status is "paused by Nova (gate)" with a resume time, and one `$FE` is sent after the resume dwell

#### Scenario: Resume accepted before the state report
- **WHEN** Nova resumes its pause and `$FE` is answered `$OK` before any `$AT` or `$GS` reply shows the new state
- **THEN** the status is "paused by Nova (resuming)" until the next state reading, which decides between "charging" and "paused by Nova (user pause)"

#### Scenario: Resume that waits for the sun
- **WHEN** the user resumed a user pause in mode Solar and the solar cap alone closed the gate before `$FE` was sent
- **THEN** the status is "paused by Nova (gate)", and one `$FE` is sent when the surplus is steady
