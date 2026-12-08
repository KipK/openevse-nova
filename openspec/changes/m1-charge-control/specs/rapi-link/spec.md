# Spec Delta

## MODIFIED Requirements

### Requirement: Run state reconciliation
Nova SHALL pause with `$FS` to match a pause target, re-sent at most once per 1000 ms while the controller is observed active after it. Nova SHALL resume with `$FE` only for a run target marked wake, once its current is applied and the boot lock released, while the controller is sleeping, disabled or paused by Nova. The final reply to `$FS`/`$FE` SHALL be reported. Nova SHALL NOT send `$FD` in normal operation and SHALL NOT attempt to clear a controller fault.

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
- **THEN** `$SC 16 V` is sent, then `$FE`, and the `$FE` reply is reported as "run state applied: running"

#### Scenario: Wake waits for the boot-lock release
- **WHEN** the controller sleeps with the boot-lock flag 0x4000 set, the heartbeat is available, and the target is "run at 16 A" with wake
- **THEN** the frames are sent in the order `$SC 16 V`, `$SB`, `$FE`

### Requirement: Link output invariants
For any sequence of inputs, every `$SC <n> V` SHALL have n ≤ the target current in force when sent; no `$FE` SHALL be sent unless the target in force is a fresh current-generation run target marked wake; no `$SB` SHALL be sent while the target is pause, absent or of another generation; no `$FS` SHALL be sent from a target of another generation (except the immediate re-send of the target in force after `$AB`); every `$SY a b` SHALL have a = configured interval and b = 6.

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets (with and without wake), generations and feature requests are applied
- **THEN** every invariant holds, no pulse is sent while down or with a stale target, and no `$SY 165`, `$SY 0 x` or `$FD` is ever emitted

## ADDED Requirements

### Requirement: Next command is chosen when the frame is taken
The link SHALL choose its next command only when the runtime takes the next frame, from the target in force at that moment. A target set after an input and before the frame is taken SHALL replace any action derived from the previous target.

#### Scenario: Target replaced before the frame is taken
- **WHEN** the target is "pause" during a controller fault, an `$AT` reports state 0x03, and the core sets "run at 16 A" before the next frame is taken
- **THEN** no `$FS` is sent

#### Scenario: Decrease set between two frames
- **WHEN** a `$GG` reply completes the command in flight and the core sets "run at 10 A" (from 16 A) before the next frame is taken
- **THEN** the next frame is `$SC 10 V`
