# Spec Delta

## ADDED Requirements

### Requirement: A paused controller may be unlocked asleep
With a pause target that asks for the release of the boot lock, Nova SHALL send `$SB` only by every rule of a release for a run target (heartbeat, voltage, fresh target of the generation, booting controller, refusal, no answer), and only to a controller known to sleep by Nova's `$FS` ("The sleep behind a release under a pause"). No `$FE` SHALL follow it.

#### Scenario: Asleep and locked
- **WHEN** the target is a pause that asks for the release, `$FS` was accepted and the next `$GS` shows 0xFE with flag 0x4000
- **THEN** `$SB` is sent once, and the following `$GS` shows 0xFE without the flag

#### Scenario: Pause that does not ask for it
- **WHEN** the target is a pause without that request and the controller sleeps with its lock
- **THEN** no `$SB` is sent

#### Scenario: Release refused
- **WHEN** the reply to this `$SB` is `$OK 1`
- **THEN** it is reported and retried only after a later `$GS` shows no fault, and the controller stays paused

### Requirement: The sleep behind a release under a pause
A release under a pause SHALL need all of these:
- a `$FS` accepted since the controller's last boot;
- a `$GS` sent after it, at most 1000 ms before `$SB`, that shows 0xFE with the lock flag 0x4000 and without the delay timer flag 0x1000, and no debug console frame sent since;
- no missed heartbeat waiting to be cleared;
- a capacity not above the cap of the pause, set again as "The current is set again right before a start" says.

#### Scenario: Not asleep yet
- **WHEN** the target is a pause that asks for the release and the last `$GS` shows state 0x00 with the flag
- **THEN** no `$SB` is sent before a `$GS` shows 0xFE

#### Scenario: Current not lowered yet
- **WHEN** the controller rebooted to its stored maximum of 32 A, the permitted current is 10 A, and the `$SC` that lowers it was refused and waits for its retry
- **THEN** no `$SB` is sent before 10 A or less is set

#### Scenario: Old reading
- **WHEN** the release is asked for 3000 ms after the last `$GS`, which showed 0xFE with the flag
- **THEN** no `$SB` is sent before the next `$GS` shows it again

#### Scenario: Reboot between the reading and the release
- **WHEN** the controller resets, unseen, 1500 ms after such a `$GS`, and the release is asked for while it is still silent
- **THEN** no `$SB` is sent, and the controller finds none in its serial port when it starts

#### Scenario: Delay timer enabled
- **WHEN** the controller sleeps with its lock, by Nova's `$FS`, and its flags also show 0x1000
- **THEN** no `$SB` is sent as long as a `$GS` shows 0x1000

#### Scenario: Unseen reboot to the stored maximum
- **WHEN** `$AT 00` and `$AB` are lost, and the next `$GS` shows 0x00 with the lock after a `$FS`, answered or not
- **THEN** the capacity read before that reboot allows no `$SB`: one is set or read back first

#### Scenario: Console frame before the release
- **WHEN** the debug console sent `$FE` to a controller read asleep and locked, and the `$GS` after it is lost
- **THEN** no `$SB` is sent before a new `$GS` shows 0xFE

### Requirement: The current is set again right before a start
Before every `$SB` and `$FE` Nova SHALL send `$SC` with the current of the target in force, for a pause its cap or the lower current last read, even when already applied. The `$SB` or `$FE` SHALL be the next control frame once that `$SC` is applied; a `$FE` MAY also follow its `$SB` directly. Otherwise a new `$SC` SHALL come first, the same one at most once per 1000 ms.

#### Scenario: Unseen reset, then a resume
- **WHEN** a controller asleep with its lock at 6 A resets unseen to 0x00 and its stored maximum of 32 A, and a run target of 6 A marked wake comes before the next reading
- **THEN** `$SC 6 V` then `$SB` are sent, and the charge starts at 6 A

#### Scenario: Unseen reset, no voltage check
- **WHEN** the same happens 20 s after the reset, with a controller that measures its voltage itself, `$AT` lost, and a target of 10 A
- **THEN** the charge starts at 10 A

#### Scenario: Unseen reset, release under a pause
- **WHEN** the reset comes between the `$GS` and the `$SB` of a release under a pause with a cap of 10 A
- **THEN** no more than 10 A is set when the charge starts, and `$FS` follows at the first reading that shows it

#### Scenario: Unseen reset without a boot lock
- **WHEN** a controller without boot lock nor voltage check resets unseen during a pause at 6 A, charges at its stored maximum of 32 A until Nova's `$FS`, and a resume at 6 A comes before the next `$GC`
- **THEN** `$SC 6 V` is sent and applied before `$FE`, and the charge resumes at 6 A

#### Scenario: Current not confirmed
- **WHEN** the `$SC` before the release or the wake gets no answer
- **THEN** no `$SB` and no `$FE` is sent before a `$SC` is applied

#### Scenario: Slow turns
- **WHEN** every turn of Nova comes 200 ms after the reply to `$SC`
- **THEN** at most one such `$SC` is sent per 1000 ms, and polls and heartbeats go on

### Requirement: A start that gets no answer takes the link down
Failures of `$SB` and of `$FE` SHALL count toward "link down" on their own: the answer to the `$SC` that goes before each retry SHALL NOT reset them.

#### Scenario: Wake never answered
- **WHEN** `$SC` is answered and `$FE` gets no reply, or only `$NK` without sequence id, each time
- **THEN** three `$FE` are sent, the failure is reported, and the link goes down

## MODIFIED Requirements

### Requirement: Retries of control commands use the current target
A retried `$SC`, `$FS` or `$FE` SHALL be rebuilt from the target in force at re-send time, not copied from the failed attempt. A target change SHALL be able to pre-empt the retry of any lower-priority command.

#### Scenario: Decrease during a retry window
- **WHEN** `$SC 16 V` timed out and the target becomes 10 A before the re-send
- **THEN** the next frame is `$SC 10 V`, not `$SC 16 V`

#### Scenario: Re-send after a reboot gets no answer
- **WHEN** the boot lock is disabled, the target in force is 32 A, `$AB` arrives, and the `$SC 32 V` sent at once gets no answer
- **THEN** the next `$SC` is `$SC 6 V`, and no more than 6 A is asked for before the resync ends and a target of the new generation is given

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
