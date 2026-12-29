## MODIFIED Requirements

### Requirement: Run state reconciliation
Nova SHALL pause with `$FS` to match a pause target, re-sent at most once per 1000 ms while the controller is observed active after it. It SHALL resume with `$FE` only for a run target marked wake, once its current is applied and the boot lock released, while the controller sleeps (0xFE) or was paused by Nova. Except as `vehicle-wake` says, it SHALL send no `$FD`, and neither `$FS` nor `$FE` to a disabled controller (0xFF). It SHALL send neither to a faulted one, nor try to clear a fault.

#### Scenario: Pause requested
- **WHEN** the target becomes "pause" and the controller state is 0x03
- **THEN** `$FS` is sent and `$FD` is never sent

#### Scenario: Controller fault
- **WHEN** `$GS` reports a fault state (0x04 to 0x0B or 0x0E to 0x11)
- **THEN** the fault is reported and no command is sent to clear it

#### Scenario: Run target without wake leaves a sleeping controller
- **WHEN** a resync completes with the controller in state 0xFE and the first target of the new generation is "run at 16 A" without wake
- **THEN** no `$FE` is sent and the controller stays in state 0xFE

#### Scenario: Controller sleeps by itself under a run target
- **WHEN** the target is "run at 16 A" without wake and an `$AT` reports state 0xFE
- **THEN** no `$FE` and no `$FS` are sent

#### Scenario: Wake target resumes a paused controller
- **WHEN** `$FS` was acknowledged and the target becomes "run at 16 A" with wake
- **THEN** `$SC 16 V` is sent, then `$FE`

#### Scenario: Wake waits for the boot-lock release
- **WHEN** the controller sleeps with the boot-lock flag 0x4000 set, the heartbeat is available, and the target is "run at 16 A" with wake
- **THEN** the frames are sent in the order `$SC 16 V`, `$SB`, `$FE`

#### Scenario: Wake resumes a controller that slept by itself
- **WHEN** the controller was running under a run target of the current generation, then reports state 0xFE on its own, and the target becomes "run at 16 A" with wake
- **THEN** `$FE` is sent once in the same generation

#### Scenario: Disabled controller is left alone
- **WHEN** the controller reports state 0xFF, not from a `$FD` of `vehicle-wake`, and the target is "pause", then "run at 16 A" with wake
- **THEN** neither `$FS` nor `$FE` is sent

### Requirement: Link output invariants
For any sequence of inputs, every `$SC <n> V` SHALL have n ≤ the target current in force when sent; no `$FE` SHALL be sent unless the target in force is a fresh current-generation run target marked wake; no `$FS` SHALL be sent from another generation's target (except the immediate re-send after `$AB`); no `$FD` SHALL be sent unless `vehicle-wake` allows it; every `$SY a b` SHALL have a = configured interval and b = 6.

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets (hold, plain, wake), generations, feature requests and controller boots (also split: serial port open, `$AT 00`, `$AB`, with frames buffered until `$AB`) are applied
- **THEN** every invariant holds, no pulse is sent while down or with a stale target, and no `$SY 165` or `$SY 0 x` is ever emitted, nor any `$FD` without a target that asks for a switch-off

#### Scenario: Random operation sequences with switch-offs
- **WHEN** the same inputs are applied with targets that ask for a switch-off of 10 s or 30 s
- **THEN** every invariant holds, each `$FD` is the next frame after a `$GS` answer that shows state 0xFE with the relay open, at most 50 ms after it, the relay of the controller is open when it processes it, and no `$FE` follows a `$FD` before the time asked
