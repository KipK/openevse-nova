# Spec Delta

## MODIFIED Requirements

### Requirement: Explicit pause and resume commands
A pause command in mode Normal or Solar SHALL pause at once until a resume and SHALL NOT be persisted. A resume command SHALL be refused while the mode is Off, any gate is closed (listed in the reason; exceptions: "A resume in mode Solar waits for the sun", "A resume ends a reached limit") or the controller is disabled. An accepted resume SHALL end a user pause or an external stop and request an immediate resume, cancelled by a closing gate, a new external stop, a pause or mode Off.

#### Scenario: User pause
- **WHEN** the controller charges in mode Normal and the user sends pause
- **THEN** `$FS` is the next control frame, the status is "paused by Nova (user pause)", and no `$FE` is sent after the resume dwell

#### Scenario: User resumes an external stop
- **WHEN** the controller went to sleep by itself and the user sends resume with every gate open
- **THEN** `$FE` is sent and the status becomes "charging" once the controller reports state 0x03

#### Scenario: Resume with a closed gate
- **WHEN** the heartbeat is unavailable and the user sends resume
- **THEN** the command is refused with reason "gate closed: heartbeat unavailable" and nothing is sent

#### Scenario: Resume cancelled by a closing gate
- **WHEN** resume is accepted while `$SC 16 V` is still pending, and the fault reading goes stale before `$FE` is sent
- **THEN** no `$FE` is sent, and none is sent later without a new resume or the dwell

#### Scenario: Resume with only the session limit reached
- **WHEN** the only closed gate is "session limit reached", the minimum off time has passed, and the user sends resume
- **THEN** the command is accepted and the session limit ends

### Requirement: User settings boundary
Nova SHALL start from given user settings (mode, permanent limit, temporary limit, session limit) and SHALL expose them in the state with a revision number incremented on every change, including the end of a temporary or session limit and a session limit reached, so they can be persisted from the state without relying on events. A restored current limit outside 6000 mA to the installer maximum SHALL be clamped into that range with a warning.

#### Scenario: Restored mode Off
- **WHEN** Nova starts with mode Off while the controller charges
- **THEN** `$FS` is the first control frame after the resync and no `$FE` is sent

#### Scenario: Restored limit above the installer maximum
- **WHEN** Nova starts with a permanent limit of 40000 mA and an installer maximum of 32000 mA
- **THEN** the permanent limit is 32000 mA, the settings revision is incremented, and a "settings clamped" warning is emitted

#### Scenario: Settings change survives event overflow
- **WHEN** the user lowers the permanent limit to 10000 mA and 40 more events are emitted before any is drained
- **THEN** the state shows the permanent limit 10000 mA with a settings revision one higher than before

#### Scenario: Counting is not a settings change
- **WHEN** a session limit counts from 0 to 5000 Wh without being reached
- **THEN** the settings revision does not change
