## MODIFIED Requirements

### Requirement: The current is put back right after a write that changes it
After `$SC <n>`, `$SL 1` or `$SL 2`, answered, refused or timed out, the next frame SHALL be `$SC <x> V`, before the resync, and never `$FS`. x SHALL be the lowest of the current of the target (during a pause, the permitted current), the permitted current when the frame leaves, the last current read before the write, and `n` after `$SC <n>`. It SHALL be 6 A at least, and 6 A without a fresh target or a current read.

#### Scenario: Persistent maximum
- **WHEN** `$SC 32` is submitted with a live grant, without a vehicle, with a target and a last current read of 16 A
- **THEN** it is sent once, the next frame is `$SC 16 V`, and the resync follows

#### Scenario: Reply to the maximum lost
- **WHEN** `$SC 32` gets no answer, a vehicle is plugged in, and the target and the last current read are 16 A
- **THEN** the frame after `$SC 32` is `$SC 16 V`

#### Scenario: Service level
- **WHEN** `$SL 2` is answered in Off, and the permitted current and the last current read are 16 A
- **THEN** the next frame is `$SC 16 V`

#### Scenario: During a pause
- **WHEN** Nova pauses the charger, the permitted current is 10 A, the last current read 16 A, and `$SC 32` is answered
- **THEN** the next frame is `$SC 10 V`, and neither `$FS` nor `$FE` is sent for it

#### Scenario: Stale target
- **WHEN** the target is stale and `$SC 32` is answered
- **THEN** the next frame is `$SC 6 V`

#### Scenario: Reduced by heat
- **WHEN** the target is 32 A, the controller has reduced its current to 16 A, and `$SC 32` is answered
- **THEN** the next frame is `$SC 16 V`

#### Scenario: Permitted current lowered meanwhile
- **WHEN** the target is 16 A, the permitted current falls to 8 A while `$SC 32` waits for its answer
- **THEN** the next frame is `$SC 8 V`

#### Scenario: Maximum lowered
- **WHEN** the target and the last current read are 32 A, and `$SC 16` is answered, or its answer is lost
- **THEN** the next frame is `$SC 16 V`, also on `9.4.3.core.lcd`, which would accept `$SC 32 V`
