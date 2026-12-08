# Spec Delta

## MODIFIED Requirements

### Requirement: Run state reconciliation
Nova SHALL pause with `$FS` to match a pause target, re-sent at most once per 1000 ms while the controller is observed active after it. Nova SHALL resume with `$FE` only for a run target marked wake, once its current is applied and the boot lock released, while the controller sleeps (0xFE) or was paused by Nova. Nova SHALL send neither `$FS` nor `$FE` to a disabled (0xFF) or faulted controller, SHALL NOT send `$FD`, and SHALL NOT attempt to clear a fault.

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

#### Scenario: Disabled controller is left alone
- **WHEN** the controller reports state 0xFF and the target is "pause", then "run at 16 A" with wake
- **THEN** neither `$FS` nor `$FE` is sent

### Requirement: Boot lock is released last
When `$GS` shows the boot-lock flag 0x4000, Nova SHALL send `$SB` only after the heartbeat is available, the voltage is set, and a run target of the current generation that does not hold the controller has been applied. Without such a target, `$SB` SHALL NOT be sent.

#### Scenario: Controller rebooted mid-session
- **WHEN** the resync after `$AB` shows boot lock and the core target is "run at 16 A" of the current generation
- **THEN** Nova sends `$SC 16 V`, then `$SB`, and no `$SB` precedes `$SC`

#### Scenario: No target yet
- **WHEN** the link is synced, the boot-lock flag is set and the core has not provided a target of the current generation
- **THEN** no `$SB` is sent and the controller stays locked

#### Scenario: Boot lock release refused
- **WHEN** the reply to `$SB` is `$OK 1`
- **THEN** "boot lock release refused (controller fault)" is reported and `$SB` is retried only after a later `$GS` shows no fault

#### Scenario: Held run target keeps the lock
- **WHEN** the resync after `$AB` shows boot lock in state 0x00 and the core target is "run at 16 A" with hold
- **THEN** `$SC 16 V` is sent, no `$SB` and no `$FE` are sent, and the controller stays locked

#### Scenario: Hold lifted
- **WHEN** the target then changes from "run at 16 A" with hold to "run at 16 A" with wake
- **THEN** `$SB` is sent

### Requirement: Link output invariants
For any sequence of inputs, every `$SC <n> V` SHALL have n ≤ the target current in force when sent; no `$FE` SHALL be sent unless the target in force is a fresh current-generation run target marked wake; no `$SB` SHALL be sent while the target is pause, hold, absent or of another generation; no `$FS` SHALL be sent from another generation's target (except the immediate re-send after `$AB`); every `$SY a b` SHALL have a = configured interval and b = 6.

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets (hold, plain, wake), generations and feature requests are applied
- **THEN** every invariant holds, no pulse is sent while down or with a stale target, and no `$SY 165`, `$SY 0 x` or `$FD` is ever emitted

## ADDED Requirements

### Requirement: Next command is chosen when the frame is taken
The link SHALL choose its next command only when the runtime takes the next frame, using the time given at that moment and the target then in force. A target set after an input and before the frame is taken SHALL replace any action derived from the previous target.

#### Scenario: Target replaced before the frame is taken
- **WHEN** the target is "pause" during a controller fault, an `$AT` reports state 0x03, and the core sets "run at 16 A" before the next frame is taken
- **THEN** no `$FS` is sent

#### Scenario: Decrease set between two frames
- **WHEN** a `$GG` reply completes the command in flight and the core sets "run at 10 A" (from 16 A) before the next frame is taken
- **THEN** the next frame is `$SC 10 V`

### Requirement: Run command state is exposed
The snapshot SHALL expose the latest `$FS` or `$FE` command as a level: which one, when it was sent, its outcome (pending, accepted, refused by `$NK`, unconfirmed after failed attempts or a reboot) and whether an active state (0x01 to 0x03) was observed after it was sent. It SHALL survive controller reboots and event-queue overflow.

#### Scenario: State report before the reply
- **WHEN** `$FS` is sent and the controller emits `$AT FE` before its `$OK`
- **THEN** the snapshot shows state 0xFE together with `$FS` pending, then `$FS` accepted

#### Scenario: Resume refused
- **WHEN** the reply to `$FE` is `$NK` with the matching sequence id
- **THEN** the snapshot shows `$FE` refused

#### Scenario: Pause reply lost
- **WHEN** `$FS` gets no reply on 3 attempts and the link goes down
- **THEN** the snapshot shows `$FS` unconfirmed

### Requirement: Pause only on a current state reading
Before sending `$FS`, the link SHALL hold a state reading younger than the `$GS` poll period (5000 ms by default). Otherwise it SHALL read `$GS` first and send `$FS` only if that reading shows no fault, because a pause would turn a fault into sleeping.

#### Scenario: Stale state before a pause
- **WHEN** the target becomes "pause" and the last state reading is 12000 ms old
- **THEN** `$GS` is sent before `$FS`, and `$FS` is not sent if `$GS` reports state 0x06
