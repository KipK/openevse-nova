# Spec Delta

## MODIFIED Requirements

### Requirement: Run state reconciliation
Nova SHALL pause with `$FS` to match a pause target, re-sent at most once per 1000 ms while the controller is observed active after it. Nova SHALL resume with `$FE` only for a run target marked wake, once its current is applied and the boot lock released, while the controller sleeps (0xFE) or was paused by Nova. After a `$FE` gets a final answer (`$OK` or `$NK`) with no active state received since, Nova SHALL NOT send another `$FE`, across resyncs too, until a target not marked wake was set. Nova SHALL send neither `$FS` nor `$FE` to a disabled (0xFF) or faulted controller, SHALL NOT send `$FD`, and SHALL NOT attempt to clear a fault.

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

#### Scenario: Resume accepted but controller still asleep
- **WHEN** the target is "run at 16 A" with wake and `$FE` is answered `$OK` while the controller keeps reporting state 0xFE
- **THEN** no other `$FE` is sent, and one more is sent only after the target changed to a run target without wake and back to wake

#### Scenario: Refused resume not repeated after a resync
- **WHEN** `$FE` is answered `$NK` with the matching sequence id, then the link goes down and resyncs with the same wake target
- **THEN** no other `$FE` is sent

#### Scenario: Disabled controller is left alone
- **WHEN** the controller reports state 0xFF and the target is "pause", then "run at 16 A" with wake
- **THEN** neither `$FS` nor `$FE` is sent

### Requirement: Boot lock is released last
When `$GS` shows the boot-lock flag 0x4000, Nova SHALL send `$SB` only after the heartbeat is available, the voltage is set, and a run target of the current generation that does not hold the controller has been applied. Without such a target, `$SB` SHALL NOT be sent. After an `$AT 00` with the boot-lock flag, Nova SHALL NOT send `$SB` until that reboot is handled (`$AB`, or a lost reboot detected, a `$GS` or `$GG` answered after the `$AT 00` included) and the resync has run. After a `$SB` without an answer (timeout or bare `$NK`), Nova SHALL send `$SB` again only after a `$GS` answered since.

#### Scenario: Controller rebooted mid-session
- **WHEN** the controller reboots during a charge, the resync after `$AB` shows boot lock, and the core target is "run at 16 A" of the current generation with hold (its minimum off time), then without hold 60000 ms after the reboot
- **THEN** Nova sends `$SC 16 V` at once and `$SB` only once the hold is lifted, and no `$SB` precedes `$SC`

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

#### Scenario: No boot lock release during the controller POST
- **WHEN** the link is synced with an unlock run target over an unlocked controller, the controller reboots from state A and reports `$AT 00` with flag 0x4000, then sends `$AB` after its POST
- **THEN** no `$SB` is sent before `$AB`; after it `$SC` is re-sent, the link resyncs, and `$SB` follows the post-sync `$SC`

#### Scenario: Boot notice lost after a boot report
- **WHEN** the same reboot's `$AB` is lost, also with the lock never seen released and no voltage check
- **THEN** the next `$GS` or `$GG` answered is treated as a lost reboot, the link resyncs, and `$SB` follows the resync

#### Scenario: Unanswered boot lock release
- **WHEN** a `$SB` gets no answer because the controller restarted, and its retry would reach it before its `$AT 00`
- **THEN** a `$GS` is read first; the controller answers it only after its `$AT 00` and `$AB`, and `$SB` follows the resync

#### Scenario: Boot lock release never answered
- **WHEN** every `$SB` gets a bare `$NK` or no reply while `$GS` is answered
- **THEN** after 3 unanswered `$SB` the link goes down and probes as for any failing command; the controller stays locked

### Requirement: Link output invariants
For any sequence of inputs, every `$SC <n> V` SHALL have n ≤ the target current in force when sent; no `$FE` SHALL be sent unless the target in force is a fresh current-generation run target marked wake; no `$SB` SHALL be sent while the target is pause, hold, absent or of another generation, after a received `$AT 00` with the boot-lock flag until that reboot is handled, or as a retry into a booting controller without a `$GS` answered since the unanswered `$SB`; no `$FS` SHALL be sent from another generation's target (except the immediate re-send after `$AB`); every `$SY a b` SHALL have a = configured interval and b = 6.

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets (hold, plain, wake), generations, feature requests and controller boots (also split: serial port open, `$AT 00`, `$AB`, with frames buffered until `$AB`) are applied
- **THEN** every invariant holds, no pulse is sent while down or with a stale target, and no `$SY 165`, `$SY 0 x` or `$FD` is ever emitted

### Requirement: Controller reboot is handled immediately
On `$AB`, also during a resync, Nova SHALL fail the in-flight command ("controller rebooted"), mark the heartbeat unavailable and settings unknown, reset the failure count, re-send at once the target in force (`$FS` then `$SC 6 V` if pause, else `$SC <target A> V` capped at 6 A unless synced with a fresh current-generation target), or `$SC 6 V` if none or instead of `$FS` after a POST failure or in a fault, then resync. POST-failure postcodes (07, 08, 09, 11) SHALL be reported as a fault.

#### Scenario: Reboot while a command is pending
- **WHEN** `$GG :30` is pending, the target in force is 16 A and `$AB 00 9.0.0.core` arrives
- **THEN** `$GG :30` fails with reason "controller rebooted", `$SC 16 V` is sent next, and the resync follows with `$GV`

#### Scenario: Boot lock disabled and controller reboots during charge
- **WHEN** the boot lock is disabled, the target in force is 10 A, and `$AB` arrives
- **THEN** `$SC 10 V` is the first frame sent after `$AB`, before `$GV`

#### Scenario: Controller reboot while the link is down
- **WHEN** the boot lock is disabled, the target in force is 16 A, the link is down after 3 timeouts, and `$AB 00 9.0.0.core` arrives (the controller restarts at its 32 A EEPROM maximum)
- **THEN** `$SC 6 V` is the first frame sent after `$AB`, before `$GV`; `$SC 16 V` is sent only after the resync completes and the core sends a current-generation target

#### Scenario: Reboot with a pause target
- **WHEN** the target in force is "pause" and `$AB 00 9.0.0.core` arrives (the controller restarts at its 32 A EEPROM maximum)
- **THEN** `$FS`, then `$SC 6 V`, then `$GV` are sent, so a controller that wakes by itself before Nova sets its current runs at 6 A, not at its EEPROM maximum

#### Scenario: POST failure at boot
- **WHEN** no target is in force and `$AB 08 9.0.0.core` arrives
- **THEN** a controller fault "POST failed (08)" is reported, `$SC 6 V` is sent, and the resync still begins with `$GV`

#### Scenario: POST failure with a pause target
- **WHEN** the target in force is "pause", the controller sleeps (0xFE), and `$AB 08 9.0.0.core` arrives (stuck relay, controller staying in state 0x08)
- **THEN** `$SC 6 V` then `$GV` are sent; no `$FS`, `$FE` or `$SB` is sent, and the controller stays in state 0x08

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
The snapshot SHALL expose, as a level that survives event-queue overflow, the latest `$FS` or `$FE` of the current controller boot (including the re-send after `$AB`): which one, when it was sent, its outcome (pending, accepted, refused by `$NK`, unconfirmed after failed attempts) and whether an active state (0x01 to 0x03) was received after that outcome. A controller reboot or an `$AT` reporting state 0x00 SHALL clear it.

#### Scenario: Trailing state report after the pause is sent
- **WHEN** the `$AT 03` emitted after a previous `$SC` reply is received after `$FS` was sent, then `$OK`, then `$AT FE`
- **THEN** the snapshot shows `$FS` accepted with no active state received after its outcome

#### Scenario: State report before the reply
- **WHEN** `$FS` is sent and an `$AT FE` is received before its `$OK` (not the controller's normal order)
- **THEN** the snapshot shows state 0xFE together with `$FS` pending, then `$FS` accepted

#### Scenario: Boot state report clears the run command
- **WHEN** `$FS` was accepted and the controller, rebooting, sends `$AT 00`, then `$AT FE` (delay timer), then `$AB`
- **THEN** the run command is cleared at `$AT 00` and the snapshot shows no `$FS` when state 0xFE is observed

#### Scenario: Controller reboot clears the run command
- **WHEN** `$FS` was accepted and `$AB` arrives with no target in force
- **THEN** the snapshot shows no run command until the next `$FS` or `$FE` is sent

#### Scenario: Resume refused
- **WHEN** the reply to `$FE` is `$NK` with the matching sequence id
- **THEN** the snapshot shows `$FE` refused

#### Scenario: Pause reply lost
- **WHEN** `$FS` gets no reply on 3 attempts and the link goes down
- **THEN** the snapshot shows `$FS` unconfirmed

### Requirement: Pause only on a current state reading
Before sending `$FS`, except the re-send right after `$AB`, the link SHALL hold a state reading younger than the `$GS` poll period plus the reply timeout (7000 ms by default). Otherwise it SHALL read `$GS` first and send `$FS` only if that reading shows no fault, as a pause would turn a fault into sleeping. A failed or refused `$GS` SHALL be retried at most once per 1000 ms; 3 consecutive refusals SHALL mark the controller unsupported.

#### Scenario: Stale state before a pause
- **WHEN** the target becomes "pause" and the last state reading is 12000 ms old
- **THEN** `$GS` is sent before `$FS`, and `$FS` is not sent if `$GS` reports state 0x06

#### Scenario: Recent state reading
- **WHEN** the target becomes "pause" and the last state reading is 6500 ms old
- **THEN** `$FS` is sent without a `$GS` before it

#### Scenario: State read refused
- **WHEN** the target becomes "pause", the state reading is stale and `$GS` is answered `$NK` with sequence id
- **THEN** `$FS` is not sent and `$GS` is not sent again within 1000 ms

#### Scenario: State read keeps being refused
- **WHEN** `$GS` is answered `$NK` with sequence id 3 times in a row while a pause is pending
- **THEN** the link reports the controller unsupported, which closes the "unsupported controller" gate

### Requirement: Reboot during a link cut
When the boot lock was seen released before the link went down and the resync `$GS` shows the boot-lock flag 0x4000 again, Nova SHALL treat it as a controller reboot whose notice was lost: report it, clear the run command, and resync again. A link cut without such evidence SHALL keep the run command.

#### Scenario: Reboot during a link cut
- **WHEN** the boot lock was released, the link goes down, the controller reboots unseen with its boot lock enabled, and the link resyncs
- **THEN** a "controller rebooted (notice lost)" is reported and the run command of the previous boot is cleared
