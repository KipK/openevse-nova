## MODIFIED Requirements

### Requirement: A badge controls the current charge
The granting badge, or any known badge for a remote grant, SHALL stop a running charge or cancel a pending start, including a wait for sun or schedule. A stop SHALL revoke permission and end Boost. If already stopped by a user pause or reached limit, the eligible badge SHALL request a restart instead and become the granting badge on acceptance, once the controller is read asleep. Other badges SHALL have no effect. A stop SHALL never be refused, also without a controller link.

#### Scenario: Start, stop and restart offline
- **WHEN** a driver in Normal with a connected car and no network presents the same known badge three times, removing it between taps, with enough time for each start
- **THEN** the first starts charging, the second requests sleep and closes access, and the third starts again without unplugging or using a screen

#### Scenario: Stop a remote charge locally
- **WHEN** an accepted network Resume started charging without a badge and a known badge is presented
- **THEN** the charge stops and another start needs new permission

#### Scenario: Start when the selected mode permits
- **WHEN** a connected car is waiting for sun in Solar or for a slot in Scheduled and the driver presents a known badge to start
- **THEN** Nova keeps the mode, starts no Boost and charges automatically when the mode and protections allow it, with no second tap

#### Scenario: Cancel a scheduled start
- **WHEN** a driver taps again while waiting for the next slot
- **THEN** permission ends and that slot starts nothing

#### Scenario: Resume after someone paused
- **WHEN** a user pauses a badge-started charge over HTTP and the same badge is then presented
- **THEN** the driver can resume with that tap alone

#### Scenario: Stop during a link cut
- **WHEN** the granting badge is presented while the controller link is down during a charge
- **THEN** permission ends at once and the charge is paused when the link returns

#### Scenario: Tap before the pause is answered
- **WHEN** the granting badge is presented while a pause or a reached limit has asked for sleep but the controller still charges
- **THEN** the tap is a stop and nothing restarts

#### Scenario: Stop while a protection holds
- **WHEN** the granting badge is presented while load shedding or a fault holds the authorized charge
- **THEN** permission ends and nothing starts when the protection clears

#### Scenario: Different badges
- **WHEN** A grants access, B is also known, then B and an unknown badge are presented
- **THEN** A still owns the grant and presenting A again requests a pause
