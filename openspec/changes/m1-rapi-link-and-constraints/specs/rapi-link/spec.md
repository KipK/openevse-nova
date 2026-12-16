# Spec Delta

## Purpose

Defines how Nova owns and drives the RAPI link to the OpenEVSE controller: one serialised conversation, recovery from timeouts, corruption and controller reboots, heartbeat supervision, polling, and reconciliation of the controller's current and run state with the target decided by the domain core.

## ADDED Requirements

### Requirement: Single link owner and single command in flight
Nova SHALL route every RAPI command through one link component, and that component SHALL have at most one command awaiting a reply at any time. A command SHALL be transmitted only after the previous one has completed, failed or been abandoned.

#### Scenario: Second command waits
- **WHEN** `$GS` is awaiting its reply and a `$GG` poll becomes due
- **THEN** no bytes for `$GG` are emitted until `$GS` completes, fails or is abandoned

### Requirement: Timeout and retry with a fresh sequence id
An attempt without a matching reply within 2000 ms, or answered by a `$NK` without sequence id, SHALL count as failed. The next command SHALL then be chosen again by priority, and a retried command SHALL use a new sequence id. A reply to an earlier attempt SHALL be discarded as stale.

#### Scenario: Retry uses a new sequence id
- **WHEN** `$GS :10` gets no reply within 2000 ms and nothing of higher priority is due
- **THEN** `$GS` is re-sent with sequence id `:11`

#### Scenario: Late reply to an abandoned attempt
- **WHEN** `$GS :11` is pending and `$OK 01 0 01 0000 :10` arrives
- **THEN** the frame is discarded and `$GS :11` stays pending

#### Scenario: Bare NAK on a current command
- **WHEN** `$SC 16 V :20` is pending and `$NK^XX` arrives
- **THEN** the attempt counts as failed and `$SC` is sent again with a new sequence id

### Requirement: Retries of control commands use the current target
A retried `$SC`, `$FS` or `$FE` SHALL be rebuilt from the target in force at re-send time, not copied from the failed attempt. A target change SHALL be able to pre-empt the retry of any lower-priority command.

#### Scenario: Decrease during a retry window
- **WHEN** `$SC 16 V` timed out and the target becomes 10 A before the re-send
- **THEN** the next frame is `$SC 10 V`, not `$SC 16 V`

### Requirement: Link down after consecutive failures
After 3 consecutive failed attempts with no matched reply in between, Nova SHALL report the link down. While down it SHALL send only a `$GV` probe every 5000 ms and SHALL start a full resync on the first matched reply.

#### Scenario: All attempts time out
- **WHEN** three consecutive attempts get no reply within 2000 ms each
- **THEN** the link is reported down and the pending command fails with reason "timeout"

#### Scenario: Link restored
- **WHEN** the link is down and a matched `$OK` reply to the `$GV` probe arrives
- **THEN** the link is reported syncing and the resync sequence continues with `$GY`

### Requirement: NAK with sequence id is a final answer
A `$NK` carrying the matching sequence id SHALL complete the command as rejected and SHALL NOT be retried or counted toward link-down. During resync a rejected `$GY` or `$SY` SHALL mark the heartbeat unavailable, a rejected `$SV` SHALL be skipped, and a rejected `$GV`, `$GE`, `$GC` or `$GS` SHALL report "unsupported controller".

#### Scenario: Controller without heartbeat supervision
- **WHEN** the resync `$GY` is answered `$NK :12`
- **THEN** "heartbeat unavailable" is reported, the resync continues with `$SV`, and the link is not reported down

#### Scenario: Controller with a voltmeter rejects SV
- **WHEN** the resync `$SV 230000` is answered `$NK :13`
- **THEN** the resync continues with `$GE` and the voltage check for lost reboots is disabled

#### Scenario: Unsupported controller
- **WHEN** the resync `$GS` is answered `$NK :17`
- **THEN** "unsupported controller" is reported, no control command or pulse is sent, and the resync restarts only after an `$AB`

### Requirement: EEPROM-writing commands are read-verified, never retried blindly
Nova SHALL send `$FF <letter> <0|1>` only after a fresh `$GE` shows the feature in the other state. After a failed attempt of `$FF`, Nova SHALL re-read `$GE` and re-send only if the flag still differs, at most 3 attempts in total.

#### Scenario: Feature already in the requested state
- **WHEN** the core asks to enable the GFI self-test and `$GE` shows the GFI-test-disabled bit clear
- **THEN** no `$FF` frame is emitted and the request completes as "already set"

#### Scenario: Feature write timed out but was applied
- **WHEN** `$FF F 1` times out and the following `$GE` shows the bit now clear
- **THEN** `$FF` is not re-sent and the request completes as applied

#### Scenario: Link down rejects a feature request
- **WHEN** the link is down and the core requests a feature change
- **THEN** the request is rejected with reason "controller link down" and no frame is emitted

### Requirement: Feature changes respect the controller variant
Nova SHALL map `$GE` flag bits and `$FF` letters per controller generation and SHALL reject, without sending, a feature the detected variant's table does not support. Nova SHALL NOT refuse a feature change because of the controller firmware version: an untested generation, an unrecognised suffix or an unparseable version is read with the nearest known table (generation 8 or lower: v8; otherwise v9), with an "untested controller" warning when the generation is not 8 or 9. Every `$FF` SHALL be verified by `$GE`.

#### Scenario: Boot-lock feature on v8.2
- **WHEN** the controller reports `8.2.3.T2` and the core requests the boot-lock feature
- **THEN** the request is rejected with reason "unsupported by controller" and no frame is emitted

#### Scenario: Untested generation accepts a button feature change
- **WHEN** the controller reports `10.0.0` and the core requests the button feature change
- **THEN** an "untested controller" warning is reported, the flags are read with the v9 table, the `$FF` is sent and verified by `$GE`

#### Scenario: Unknown suffix keeps the generation
- **WHEN** the controller reports `9.0.0.weird`
- **THEN** it is read as generation 9 with an unrecognised suffix, without an "untested controller" warning

#### Scenario: Bit 0x0040 on each generation
- **WHEN** `$GE` reports flags `0040`
- **THEN** it is read as auto-start disabled on a v8 controller and as PP auto-ampacity enabled on a v9 controller

### Requirement: Disabled safety checks are reported
After every resync Nova SHALL report, as a prominent warning, each controller safety check that `$GE` shows as disabled (diode, vent, ground, stuck relay, GFI self-test, temperature, and on v9 over-current and boot lock). Nova SHALL NOT change them automatically.

#### Scenario: Ground check disabled on the controller
- **WHEN** `$GE` reports the ground-check-disabled bit 0x0008 during resync
- **THEN** a "safety check disabled: ground" warning is reported and no `$FF` frame is emitted

#### Scenario: Boot lock disabled on a v9 controller
- **WHEN** `$GE` on a v9 controller reports bit 0x2000
- **THEN** a "safety check disabled: boot lock" warning is reported and charging is not blocked

### Requirement: Controller reboot is handled immediately
On `$AB`, also during a resync, Nova SHALL fail the in-flight command ("controller rebooted"), mark the heartbeat unavailable and settings unknown, reset the failure count, re-send at once the target in force (`$FS` if pause, else `$SC <target A> V` capped at 6 A unless synced with a fresh current-generation target), or `$SC 6 V` if none or instead of `$FS` after a POST failure or in a fault, then resync. POST-failure postcodes (07, 08, 09, 11) SHALL be reported as a fault.

#### Scenario: Reboot while a command is pending
- **WHEN** `$GG :30` is pending, the target in force is 16 A and `$AB 00 9.0.0.core` arrives
- **THEN** `$GG :30` fails with reason "controller rebooted", `$SC 16 V` is sent next, and the resync follows with `$GV`

#### Scenario: Boot lock disabled and controller reboots during charge
- **WHEN** the boot lock is disabled, the target in force is 10 A, and `$AB` arrives
- **THEN** `$SC 10 V` is the first frame sent after `$AB`, before `$GV`

#### Scenario: Controller reboot while the link is down
- **WHEN** the boot lock is disabled, the target in force is 16 A, the link is down after 3 timeouts, and `$AB 00 9.0.0.core` arrives (the controller restarts at its 32 A EEPROM maximum)
- **THEN** `$SC 6 V` is the first frame sent after `$AB`, before `$GV`; `$SC 16 V` is sent only after the resync completes and the core sends a current-generation target

#### Scenario: POST failure at boot
- **WHEN** no target is in force and `$AB 08 9.0.0.core` arrives
- **THEN** a controller fault "POST failed (08)" is reported, `$SC 6 V` is sent, and the resync still begins with `$GV`

#### Scenario: POST failure with a pause target
- **WHEN** the target in force is "pause", the controller sleeps (0xFE), and `$AB 08 9.0.0.core` arrives (stuck relay, controller staying in state 0x08)
- **THEN** `$SC 6 V` then `$GV` are sent; no `$FS`, `$FE` or `$SB` is sent, and the controller stays in state 0x08

### Requirement: Lost reboot notices are detected
While synced, Nova SHALL treat as a controller reboot, handled like `$AB` except that a pause target is re-sent as `$SC 6 V` (`$FS` only after the resync `$GS`): vflag 0x4000 set after the boot lock was released; a `$GG` voltage different from the value set with `$SV`, when `$SV` was accepted; or a `$GS` elapsed time that decreased between two polls both in state 0x03 with no other state observed in between.

#### Scenario: Reboot notice lost with boot lock enabled
- **WHEN** the link is synced with the boot lock released and a `$GS` reply shows vflags with bit 0x4000 set
- **THEN** the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Reboot notice lost with boot lock disabled
- **WHEN** `$SV 230000` was accepted and a `$GG` reply reports 240000 mV
- **THEN** the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Reboot notice lost with a pause target
- **WHEN** the target in force is "pause", `$SV 230000` was accepted and a `$GG` reply reports 240000 mV
- **THEN** `$SC 6 V` then `$GV` are sent, and `$FS` is sent only after the resync `$GS` shows no fault

#### Scenario: Elapsed charge time resets
- **WHEN** two consecutive `$GS` replies in state 0x03 report elapsed times 1200 s then 3 s, with no `$AT` in between
- **THEN** the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Voltage check is blind at the controller default
- **WHEN** the configured voltage is 240000 mV and the controller reboots without a `$AB` reaching Nova
- **THEN** the voltage check does not fire, and the 5 s `$GC` poll with the above-target correction still brings the current back to the target

#### Scenario: Unplug and replug is not a reboot
- **WHEN** `$GS` reports state 0x03 with 1200 s, then `$AT` reports state 0x01 and 0x03, then `$GS` reports 0x03 with 3 s
- **THEN** the link does not treat it as a controller reboot

### Requirement: Resync sequence
On Nova start, after a controller reboot and when the link recovers, Nova SHALL send in order `$GV`, `$GY`, `$SY <interval> 6` only when the `$GY` interval or fallback differ from the configured values, `$SV <voltage_mV>`, `$GE`, `$GC`, `$GS`, then report the link synced with a new sync generation number.

#### Scenario: Heartbeat already configured
- **WHEN** the resync `$GY` reply is `$OK 30 6 0` and the configured interval is 30 s
- **THEN** no `$SY` frame is sent during the resync and the heartbeat is marked available

#### Scenario: Heartbeat configuration differs
- **WHEN** the resync `$GY` reply is `$OK 0 0 0` and the configured interval is 30 s
- **THEN** `$SY 30 6` is sent, and the heartbeat is marked available only if the reply echoes `30 6`

#### Scenario: Resync step fails
- **WHEN** `$GE` gets no reply on 3 consecutive attempts during a resync
- **THEN** the link is reported down and the resync restarts from `$GV` once a matched reply is received again

### Requirement: Resync never acts as a heartbeat pulse
The resync SHALL NOT reset the controller heartbeat timer unless the configuration differs. A missed pulse reported by `$GY` (trigger 2) SHALL be reported and cleared with `$SY <interval> 6` only after the link is synced and a target of the current sync generation exists.

#### Scenario: Restart loop does not hold off the fallback
- **WHEN** the controller heartbeat is already configured to 30 s / 6 A, and Nova restarts every 20 s without ever providing a target of the current sync generation
- **THEN** no `$SY` frame of any form is sent and the controller falls back to 6 A 30 s after the last pulse

#### Scenario: Controller fell back while Nova was rebooting
- **WHEN** the resync `$GY` reply is `$OK 30 6 2`
- **THEN** a "heartbeat missed while Nova was away" event is reported and `$SY 30 6` is sent only after a target of the current generation is received, followed by `$SC <target> V`

### Requirement: Heartbeat availability is per controller boot
The heartbeat SHALL be marked available only by a `$GY` or `$SY` reply echoing the configured interval and 6 A within the current controller boot, and SHALL be marked unavailable on `$AB`, on a detected lost reboot and when the link goes down. While unavailable, the charging gate SHALL stay closed and `$SB` SHALL NOT be sent.

#### Scenario: Heartbeat echo mismatch
- **WHEN** the reply to `$SY 30 6` is `$OK 30 10 0`
- **THEN** "heartbeat unavailable" is reported and the boot lock is not released

### Requirement: Targets are bound to a sync generation
The core SHALL refresh its target at least once per 1000 ms, even when unchanged, tagged with the sync generation it was derived from. The generation increments when a resync completes. The link SHALL ignore any target received while not synced or tagged with another generation: no `$SC`, `$FS`, `$FE`, `$SB` or pulse for it.

#### Scenario: Restart while charging emits no FS
- **WHEN** Nova starts while the controller charges in state 0x03, the core sends "pause" tagged generation 0 before the sync, then "run at 16 A" tagged generation 1 after the sync
- **THEN** no `$FS` frame is sent

#### Scenario: Target received during a resync
- **WHEN** the link is resyncing after `$AB` and the core sends "pause"
- **THEN** no `$FS` is sent for it; only the target in force at the `$AB` was re-sent

#### Scenario: Target from a previous generation
- **WHEN** the link is at sync generation 3 and receives a target tagged generation 2
- **THEN** the target is ignored and no control frame is sent for it

### Requirement: Boot lock is released last
When `$GS` shows the boot-lock flag 0x4000, Nova SHALL send `$SB` only after the heartbeat is available, the voltage is set, and a run target of the current generation has been applied. Without such a target, `$SB` SHALL NOT be sent.

#### Scenario: Controller rebooted mid-session
- **WHEN** the resync after `$AB` shows boot lock and the core target is "run at 16 A" of the current generation
- **THEN** Nova sends `$SC 16 V`, then `$SB`, and no `$SB` precedes `$SC`

#### Scenario: No target yet
- **WHEN** the link is synced, the boot-lock flag is set and the core has not provided a target of the current generation
- **THEN** no `$SB` is sent and the controller stays locked

#### Scenario: Boot lock release refused
- **WHEN** the reply to `$SB` is `$OK 1`
- **THEN** "boot lock release refused (controller fault)" is reported and `$SB` is retried only after a later `$GS` shows no fault

### Requirement: Heartbeat pulses prove a live control loop
While the link is synced, the heartbeat is available and a target of the current generation was received within the last 10000 ms, Nova SHALL send `$SY` every interval/3. Otherwise Nova SHALL NOT pulse, so the controller falls back to 6 A.

#### Scenario: Pulse period
- **WHEN** the heartbeat interval is 30 s and the link is healthy
- **THEN** a `$SY` pulse is sent every 10000 ms (±1 poll slot)

#### Scenario: Control loop stalled
- **WHEN** the core has not refreshed the target for 10000 ms
- **THEN** no further `$SY` pulse is sent and a "target stale" warning is reported

#### Scenario: Link down
- **WHEN** the link is reported down
- **THEN** no `$SY` pulse is sent until the next resync completes and a current-generation target arrives

### Requirement: A stale target never raises the current
When no target of the current generation was received within the last 10000 ms, Nova SHALL NOT send `$FE` nor an `$SC` above the last observed controller capacity, and every `$SC` it sends SHALL be at most min(target, 6 A), the comms-loss value. An observed controller capacity above that value, not only above the target, SHALL be corrected to it, with the rate limit of "Current above target is always corrected".

#### Scenario: Stale target lowers the current to the comms-loss value
- **WHEN** the target was raised to 32 A and applied, then the core stops refreshing it
- **THEN** once the target is stale, and before the controller's heartbeat fallback, `$SC 6 V` is sent once and the controller is at 6 A; no further `$SC` follows the fallback

#### Scenario: Undetected controller reboot with a stale target
- **WHEN** the 32 A target is stale, the controller is at 6 A, and it reboots without evidence (`$AB` lost, voltmeter build, boot lock disabled, state B) back to its 32 A EEPROM value, reported by `$AT`
- **THEN** `$SC 6 V` is sent within 1000 ms of that `$AT`, before the controller's own fallback

### Requirement: Synced without a target means the comms-loss value
When the link is synced and no current-generation target was accepted within 10000 ms after the sync, Nova SHALL report "target stale" and correct an observed capacity above 6 A with `$SC 6 V` (same rate limit), and SHALL NOT send `$FS`, `$FE`, `$SB` or a pulse for it. A current-generation target SHALL take over at once.

#### Scenario: First target within the TTL after sync
- **WHEN** the controller charges at 32 A, the link syncs, and the core sends its first target, 16 A, 9 s after the sync
- **THEN** no `$SC 6 V` is sent, no "target stale" warning is reported, and `$SC 16 V` follows the target

#### Scenario: Short link cut with a healthy core
- **WHEN** the target is 16 A, the link goes down and resyncs, and the core keeps refreshing its target
- **THEN** the target of the new generation arrives with the sync and no `$SC 6 V` is sent

#### Scenario: Resync with a stalled core
- **WHEN** the core stops at the start of a link cut while the controller charges at 16 A, and no target of the new generation arrives after the resync
- **THEN** a "target stale" warning and `$SC 6 V` come at sync + 10 s, before the controller's own fallback, once; no `$SY` pulse, `$FS`, `$FE` or `$SB` is sent

#### Scenario: Real target after the comms-loss correction
- **WHEN** Nova starts with no target while the controller is boot-locked at its 32 A EEPROM value, `$SC 6 V` was sent at sync + 10 s, and the core then sends "run at 16 A" allowed to release the lock
- **THEN** the lock is kept until then, and the usual order follows: `$SC 16 V` first and `$SB` last

#### Scenario: Stale target after the heartbeat fallback
- **WHEN** the target is 16 A, the core stops refreshing it at 5 s, the controller falls back to 6 A, and at 65 s `$AT` reports state 0x02 then 0x03 with capacity 6 A
- **THEN** no `$SC 16 V` and no `$FE` are sent and the controller stays at 6 A

#### Scenario: Stale-target correction after the heartbeat fallback
- **WHEN** the target 10 A is stale, `$AT` frames report capacity 16 A, and the controller falls back to 6 A before the rate-limited correction is sent
- **THEN** every correction is `$SC 6 V` and the controller stays at 6 A

### Requirement: Missed pulse is cleared without raising the current
When a `$SY` pulse is answered with `$NK`, Nova SHALL report a heartbeat-missed event, re-send `$SY <interval> 6` and then re-apply the current target. Nova SHALL NOT send `$SY 165` nor any `$SY` with interval 0.

#### Scenario: Missed pulse while Nova is alive
- **WHEN** the reply to a `$SY` pulse is `$NK 30 6 2`
- **THEN** Nova sends `$SY 30 6`, then `$SC <target> V`, and never `$SY 165`

### Requirement: Current above target is always corrected
Whenever an observed controller capacity (`$AT`, `$GC`, `$GE`) is above the target current, Nova SHALL send `$SC <target> V`, regardless of earlier clamp replies or the known controller maximum, at most once per 1000 ms for an unchanged target.

#### Scenario: Controller capacity above target
- **WHEN** the target is 10 A and an `$AT` reports capacity 16 A
- **THEN** `$SC 10 V` is sent as the next command

#### Scenario: Controller raises its own maximum
- **WHEN** the target is 20 A, `$SC 20 V` was answered `$NK 16`, and a later `$GC` reports capacity 32 A
- **THEN** `$SC 20 V` is sent within 1000 ms

#### Scenario: Flood of mismatching state reports
- **WHEN** the target is 10 A and 50 `$AT` frames reporting 16 A arrive within 1000 ms
- **THEN** at most one `$SC 10 V` is sent in that 1000 ms window

### Requirement: Current below target is not chased
Nova SHALL send `$SC <target> V` when the target changes, after a reboot or missed pulse, and, when the observed capacity is below the target, only after the controller maximum or the controller state changes.

#### Scenario: User lowers the limit during charge
- **WHEN** the target changes from 16 A to 10 A while `$GG` and `$GU` polls are due
- **THEN** `$SC 10 V` is the next command sent, ahead of the polls

#### Scenario: Request above the controller maximum
- **WHEN** the target is 32 A and `$SC 32 V` is answered `$NK 20`
- **THEN** the applied current 20 A is reported and `$SC` is not re-sent until the target, the controller maximum or the state changes

#### Scenario: Over-temperature refusal does not loop
- **WHEN** the target is 20 A, the controller throttled to 10 A, and `$SC 20 V` is answered `$NK 10`
- **THEN** `$SC` is not re-sent until the target, the controller maximum or the state changes

### Requirement: A pause applies a lowered cap
While the target is a pause (pause, Off or a closed gate), Nova SHALL send `$SC <cap> V`, with the effective cap in force rounded down to whole amps and at least 6 A, whenever the controller's capacity is known to be above it or is unknown, as a current decrease, at most once per 1000 ms for an unchanged value. Under a pause Nova SHALL NOT send a `$SC` that raises a known capacity.

#### Scenario: Cap lowered during a pause is applied
- **WHEN** the charge is paused with the controller at 16 A and the effective cap drops to 10 A
- **THEN** `$SC 10 V` is the next command sent, ahead of polls and a due pulse; a cap of 0 A gives `$SC 6 V`, and a cap raised back to 16 A sends nothing while paused

### Requirement: Run state reconciliation
Nova SHALL pause with `$FS` and resume with `$FE` to match the run/pause target, using the controller state from `$GS`/`$AT`, at most once per 1000 ms for an unchanged target. Nova SHALL NOT send `$FD` in normal operation and SHALL NOT attempt to clear a controller fault.

#### Scenario: Pause requested
- **WHEN** the target becomes "pause" and the controller state is 0x03
- **THEN** `$FS` is sent and `$FD` is never sent

#### Scenario: Controller fault
- **WHEN** `$GS` reports a fault state (0x04 to 0x0B or 0x0E to 0x11)
- **THEN** the fault is reported and no command is sent to clear it

### Requirement: Polling schedule
While synced, Nova SHALL poll `$GG` every 1000 ms, `$GS` every 5000 ms, `$GU` every 10000 ms, `$GP` every 30000 ms, and `$GC` every 5000 ms in states 0x02/0x03 and every 30000 ms otherwise, plus on every state change between unplugged and plugged. Polls SHALL yield to every other command.

#### Scenario: Vehicle plugged in
- **WHEN** an `$AT` reports a change from state 0x01 to 0x02
- **THEN** `$GC` is sent before the next scheduled `$GC` poll

### Requirement: Controller snapshot with observation times
Nova SHALL expose the latest controller values (state, vflags, current mA, voltage mV, session energy, temperatures, controller maximum A, cable cap A when known, variant, heartbeat availability, sync generation), each with the monotonic time in ms of its last observation.

#### Scenario: Value ages while the link is down
- **WHEN** the link goes down at t = 100000 ms
- **THEN** every snapshot value keeps its last observation time, which is at most 100000 ms

#### Scenario: Cable cap attribution
- **WHEN** PP auto-ampacity is active, the state is 0x02 or 0x03, and `$GC` reports a maximum of 20 A below the 32 A seen while unplugged
- **THEN** the snapshot reports a cable cap of 20 A and a controller maximum of 32 A

### Requirement: Installer-only commands are not reachable through the link
The link SHALL offer no operation that emits persistent `$SC <n>`, `$SC <n> M`, `$FF <safety> 0`, `$Z0`, `$FF E` or `$FC`, even if the codec is built with installer-only commands.

#### Scenario: Codec built with installer commands
- **WHEN** the codec is compiled with installer commands and any sequence of link operations is performed
- **THEN** no emitted frame body starts with `SC` and ends with `M`, and no `SC <n>` frame without `V` is emitted

### Requirement: Link output invariants
For any sequence of inputs, every `$SC <n> V` SHALL have n ≤ the target current in force when sent or n = 6; no `$FE` or `$SB` SHALL be sent while the target is pause, absent or of another generation; no `$FS` SHALL be sent from a target of another generation (except the immediate re-send of the target in force after `$AB`); every `$SY a b` SHALL have a = configured interval and b = 6.

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets, generations and feature requests are applied
- **THEN** every invariant holds, no pulse is sent while down or with a stale target, and no `$SY 165`, `$SY 0 x` or `$FD` is ever emitted

### Requirement: Robustness to hostile or broken input
The link SHALL never panic and SHALL use bounded memory for any received byte sequence and any order of core requests and timer ticks. Corrupt, unchecked and unsolicited frames SHALL be counted and dropped.

#### Scenario: Garbage stream
- **WHEN** 64 KiB of random bytes are delivered interleaved with timer ticks
- **THEN** the link does not panic, emits only well-formed frames, and its memory stays within its fixed buffers
