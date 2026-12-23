# Spec Delta

## ADDED Requirements

### Requirement: A paused controller may be unlocked asleep
With a pause target that asks for the release of the boot lock, Nova SHALL send `$SB` only by every rule of a release for a run target (heartbeat, voltage, fresh target of the generation, booting controller, refusal, no answer), and only when a `$FS` was accepted since the controller's last boot, a `$GS` answered after it shows 0xFE with the flag, no missed heartbeat waits to be cleared, and the capacity read back is not above the cap of the pause. No `$FE` SHALL follow it.

#### Scenario: Asleep and locked
- **WHEN** the target is a pause that asks for the release, `$FS` was accepted and the next `$GS` shows 0xFE with flag 0x4000
- **THEN** `$SB` is sent once, and the following `$GS` shows 0xFE without the flag

#### Scenario: Not asleep yet
- **WHEN** the same target is given and the last `$GS` shows state 0x00 with the flag
- **THEN** no `$SB` is sent before a `$GS` shows 0xFE

#### Scenario: Current not lowered yet
- **WHEN** the controller rebooted to its stored maximum of 32 A, the permitted current is 10 A, and the `$SC` that lowers it was refused and waits for its retry
- **THEN** no `$SB` is sent before a capacity of 10 A or less is read back

#### Scenario: Pause that does not ask for it
- **WHEN** the target is a pause without that request and the controller sleeps with its lock
- **THEN** no `$SB` is sent

#### Scenario: Release refused
- **WHEN** the reply to this `$SB` is `$OK 1`
- **THEN** it is reported and retried only after a later `$GS` shows no fault, and the controller stays paused

## MODIFIED Requirements

### Requirement: Boot lock is released last
When `$GS` shows the boot-lock flag 0x4000, Nova SHALL send `$SB` only after the heartbeat is available, the voltage is set, and a run target of the current generation that does not hold the controller has been applied, or by "A paused controller may be unlocked asleep". Otherwise `$SB` SHALL NOT be sent.

#### Scenario: Controller rebooted mid-session
- **WHEN** the controller reboots during a charge, the resync after `$AB` shows boot lock, and the core target is "run at 16 A" of the current generation with hold (its minimum off time), then without hold 30000 ms after the reboot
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

### Requirement: Link output invariants for the boot lock release
For any sequence of inputs, no `$SB` SHALL be sent while the target is hold, absent or of another generation, or a pause (exception: "A paused controller may be unlocked asleep"), after a received `$AT 00` with the boot-lock flag until that reboot is handled, or as a retry into a booting controller without a `$GS` answered since the unanswered `$SB`.

#### Scenario: Random operation sequences for the boot lock release
- **WHEN** random byte streams, ticks, targets (hold, plain, wake), generations, feature requests and controller boots (also split: serial port open, `$AT 00`, `$AB`, with frames buffered until `$AB`) are applied
- **THEN** this invariant holds
