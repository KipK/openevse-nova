# rapi-link Specification

## Purpose

Defines how Nova owns and drives the RAPI link to the OpenEVSE controller: one serialised conversation, recovery from timeouts, corruption and controller reboots, heartbeat supervision, polling, and reconciliation of the controller's current and run state with the target decided by the domain core.

## Requirements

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

#### Scenario: Re-send after a reboot gets no answer
- **WHEN** the boot lock is disabled, the target in force is 32 A, `$AB` arrives, and the `$SC 32 V` sent at once gets no answer
- **THEN** the next `$SC` is `$SC 6 V`, and no more than 6 A is asked for before the resync ends and a target of the new generation is given

### Requirement: Link down after consecutive failures
After 3 consecutive failed attempts with no matched reply in between, display commands and their replies left out of both, Nova SHALL report the link down. While down it SHALL send only a `$GV` probe every 5000 ms and SHALL start a full resync on the first matched reply.

#### Scenario: All attempts time out
- **WHEN** three consecutive attempts get no reply within 2000 ms each
- **THEN** the link is reported down and the pending command fails with reason "timeout"

#### Scenario: Link restored
- **WHEN** the link is down and a matched `$OK` reply to the `$GV` probe arrives
- **THEN** the link is reported syncing and the resync sequence continues with `$GY`

### Requirement: NAK with sequence id is a final answer
A `$NK` carrying the matching sequence id SHALL complete the command as rejected and SHALL NOT be retried or counted toward link-down, except as "A refusal during a resync is asked twice" says. During resync a `$GY` or `$SY` finally rejected SHALL mark the heartbeat unavailable, a rejected `$SV` SHALL be skipped, and a `$GV`, `$GE`, `$GC` or `$GS` finally rejected SHALL report "unsupported controller".

#### Scenario: Controller without heartbeat supervision
- **WHEN** the resync `$GY` is answered `$NK :12`, and `$GY` sent again is answered `$NK :13`
- **THEN** "heartbeat unavailable" is reported, the resync continues with `$SV`, and the link is not reported down

#### Scenario: Controller with a voltmeter rejects SV
- **WHEN** the nominal voltage is 230000 mV and the resync `$SV 229999` is answered `$NK :14`
- **THEN** the resync continues with `$GE` and the voltage check for lost reboots is disabled

#### Scenario: Unsupported controller
- **WHEN** the resync `$GS` is answered `$NK :17`, and `$GS` sent again is answered `$NK :18`
- **THEN** "unsupported controller" is reported, no control command or pulse is sent, and the resync restarts only after an `$AB`

### Requirement: EEPROM-writing commands are read-verified, never retried blindly
For a feature request of the core, Nova SHALL send `$FF <letter> <0|1>` only after a fresh `$GE` shows the feature in the other state. After a failed attempt, it SHALL re-read `$GE` and re-send only if the flag still differs, at most 3 attempts in total. An installer command SHALL follow "One path carries installer commands" instead and is never re-sent.

#### Scenario: Feature already in the requested state
- **WHEN** the core asks to disable the front button and `$GE` shows the button-disabled bit set
- **THEN** no `$FF` frame is emitted and the request completes as "already set"

#### Scenario: Feature write timed out but was applied
- **WHEN** `$FF B 0` times out and the following `$GE` shows the bit now set
- **THEN** `$FF` is not re-sent and the request completes as applied

#### Scenario: Link down rejects a feature request
- **WHEN** the link is down and the core requests a feature change
- **THEN** the request is rejected with reason "controller link down" and no frame is emitted

### Requirement: Feature changes respect the controller variant
Nova SHALL map `$GE` flag bits and `$FF` letters per controller generation, reject without sending a feature the variant's table lacks, and verify every `$FF` with `$GE`. Nova SHALL NOT refuse a feature change because of the controller firmware version: an untested, unrecognised or unparseable version is read with the nearest known table (generation 8 or lower: v8, otherwise v9), with an "untested controller" warning unless the generation is 8 or 9.

#### Scenario: Boot-lock feature on v8.2
- **WHEN** the controller reports `8.2.3.T2` and an installer turns the boot lock on
- **THEN** the command is refused and no `$FF` frame is emitted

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
After every resync Nova SHALL report, as a prominent warning, each controller safety check that `$GE` shows as disabled (diode, vent, ground, stuck relay, temperature, and on v9 over-current and boot lock). The GFI self-test SHALL NOT give a warning. Nova SHALL NOT change them automatically.

#### Scenario: Ground check disabled on the controller
- **WHEN** `$GE` reports the ground-check-disabled bit 0x0008 during resync
- **THEN** a "safety check disabled: ground" warning is reported and no `$FF` frame is emitted

#### Scenario: Boot lock disabled on a v9 controller
- **WHEN** `$GE` on a v9 controller reports bit 0x2000
- **THEN** a "safety check disabled: boot lock" warning is reported and charging is not blocked

#### Scenario: GFI self-test disabled on the controller
- **WHEN** `$GE` reports the GFI-test-disabled bit 0x0200 and no other disabled check
- **THEN** no warning is reported and no `$FF` frame is emitted

### Requirement: Controller reboot is handled immediately
On `$AB`, also during a resync, Nova SHALL fail the in-flight command ("controller rebooted"), mark the heartbeat unavailable and settings unknown, reset the failure count, re-send at once the target in force (`$FS` then `$SC 6 V` if pause, else `$SC <n> V`, n as in "Run current re-sent after a reboot is bounded"), or `$SC 6 V` if none or instead of `$FS` after a POST failure or in a fault, then resync. POST-failure postcodes (07, 08, 09, 11) SHALL be reported as a fault.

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

### Requirement: Lost reboot notices are detected
While synced, Nova SHALL treat as a controller reboot, handled like `$AB` except that a pause target is re-sent as `$SC 6 V` (`$FS` only after the resync `$GS`): vflag 0x4000 set after the boot lock was released; a `$GG` voltage different from both the reference and the unresolved value of the voltage check, while that check is enabled; or a `$GS` elapsed time that decreased between two polls both in state 0x03 with no other state observed in between.

#### Scenario: Reboot notice lost with boot lock enabled
- **WHEN** the link is synced with the boot lock released and a `$GS` reply shows vflags with bit 0x4000 set
- **THEN** the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Reboot notice lost with boot lock disabled
- **WHEN** the last accepted `$SV` is 231000 and a `$GG` reply reports 240000 mV
- **THEN** the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Reboot notice lost with a pause target
- **WHEN** the target in force is "pause", the last accepted `$SV` is 231000 and a `$GG` reply reports 240000 mV
- **THEN** `$SC 6 V` then `$GV` are sent, and `$FS` is sent only after the resync `$GS` shows no fault

#### Scenario: Elapsed charge time resets
- **WHEN** two consecutive `$GS` replies in state 0x03 report elapsed times 1200 s then 3 s, with no `$AT` in between
- **THEN** the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Voltage check is blind at the controller default
- **WHEN** the controller's build default is an unknown 235000 mV, the accepted `$SV` is 235000, and the controller reboots without a `$AB` reaching Nova
- **THEN** the voltage check does not fire, and the 5 s `$GC` poll with the above-target correction still brings the current back to the target

#### Scenario: Controller default is never the reference
- **WHEN** the effective voltage is 240000 mV, so the accepted `$SV` was `$SV 239999`, and the controller reboots without a `$AB` reaching Nova
- **THEN** the next `$GG` reports 240000 mV, the lost reboot is detected, and the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Service-level change without a reboot
- **WHEN** the accepted `$SV` is 236400 and the controller switches its service level, so its `$GG` reports 240000 mV and its current is back at its maximum
- **THEN** it is handled as a lost reboot: the target in force is re-sent and the resync restarts from `$GV`

#### Scenario: Unplug and replug is not a reboot
- **WHEN** `$GS` reports state 0x03 with 1200 s, then `$AT` reports state 0x01 and 0x03, then `$GS` reports 0x03 with 3 s
- **THEN** the link does not treat it as a controller reboot

### Requirement: Resync sequence
On Nova start, after a controller reboot and when the link recovers, Nova SHALL send in order `$GV`, `$GY`, `$SY <interval> 6` only when the `$GY` interval or fallback differ from the configured values, `$SV` with the effective grid voltage (`grid-measurement`, never at a controller default), `$GE`, `$GC`, `$GS`, then report the link synced with a new sync generation number.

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

### Requirement: Boot lock release is not sent into a booting controller
After an `$AT 00` with the boot-lock flag, Nova SHALL NOT send `$SB` until that reboot is handled (`$AB`, or a lost reboot detected, a `$GS` or `$GG` answered after the `$AT 00` included) and the resync has run. After a `$SB` without an answer (timeout or bare `$NK`), Nova SHALL send `$SB` again only after a `$GS` answered since.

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
- **WHEN** the target changes from 16 A to 10 A while `$GG` and `$GS` polls are due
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

### Requirement: A resume with a final answer is not repeated
After a `$FE` gets a final answer (`$OK` or `$NK`) with no active state received since, Nova SHALL NOT send another `$FE`, across resyncs too, until a target not marked wake was set.

#### Scenario: Resume accepted but controller still asleep
- **WHEN** the target is "run at 16 A" with wake and `$FE` is answered `$OK` while the controller keeps reporting state 0xFE
- **THEN** no other `$FE` is sent, and one more is sent only after the target changed to a run target without wake and back to wake

#### Scenario: Refused resume not repeated after a resync
- **WHEN** `$FE` is answered `$NK` with the matching sequence id, then the link goes down and resyncs with the same wake target
- **THEN** no other `$FE` is sent

### Requirement: Polling schedule
While synced, Nova SHALL poll `$GG` every 1000 ms, `$GS` every 5000 ms, `$GP` every 30000 ms, and `$GC` every 5000 ms in states 0x02/0x03 and every 30000 ms otherwise, plus on every state change between unplugged and plugged. It SHALL poll `$GF` after every resync, 5000 ms after every entry into a fault state and every 300000 ms; a `$GF` that is refused or not answered SHALL wait for the next of these times. Polls SHALL yield to every other command but those of the display.

#### Scenario: Vehicle plugged in
- **WHEN** an `$AT` reports a change from state 0x01 to 0x02
- **THEN** `$GC` is sent before the next scheduled `$GC` poll

#### Scenario: Fault counted
- **WHEN** the controller enters fault state 0x07
- **THEN** `$GF` is sent 5000 ms later, without waiting for its 300000 ms poll

#### Scenario: Fault counters refused
- **WHEN** `$GF` is answered `$NK`
- **THEN** the link stays up and synced, and `$GF` is asked again only at its next poll

#### Scenario: Fault counters never answered
- **WHEN** the controller answers everything but `$GF`
- **THEN** the link stays up and synced, and the pulses and the other polls keep their schedule

#### Scenario: Fault already there at the resync
- **WHEN** the resync finds the controller in a fault state
- **THEN** `$GF` is sent once after the resync and again 5000 ms after the fault was seen

#### Scenario: Fault that comes and goes
- **WHEN** the controller enters a fault state every 3000 ms
- **THEN** the first of these entries still leads to a `$GF` 5000 ms later

### Requirement: Controller snapshot with observation times
Nova SHALL expose the latest controller values (state, vflags, current mA, voltage mV, temperatures, controller maximum A, cable cap A when known, variant, heartbeat availability, sync generation), each with the monotonic time in ms of its last observation.

#### Scenario: Value ages while the link is down
- **WHEN** the link goes down at t = 100000 ms
- **THEN** every snapshot value keeps its last observation time, which is at most 100000 ms

#### Scenario: Cable cap attribution
- **WHEN** PP auto-ampacity is active, the state is 0x02 or 0x03, and `$GC` reports a maximum of 20 A below the 32 A seen while unplugged
- **THEN** the snapshot reports a cable cap of 20 A and a controller maximum of 32 A

### Requirement: Installer-only commands are not reachable through the link
Except as "One path carries installer commands" says, the link SHALL offer no operation that emits persistent `$SC <n>`, `$SC <n> M`, `$FF <safety> 0`, `$FF P <0|1>`, `$Z0`, `$FF E` or `$FC`, even if the codec is built with installer-only commands.

#### Scenario: Codec built with installer commands
- **WHEN** the codec is compiled with installer commands and any sequence of link operations without an installer command is performed
- **THEN** no emitted frame body starts with `SC` and ends with `M`, and no `SC <n>` frame without `V` is emitted

### Requirement: Link output invariants
For any sequence of inputs, every `$SC <n> V` SHALL have n ≤ the target current in force when sent; no `$FE` SHALL be sent unless the target in force is a fresh current-generation run target marked wake; no `$FS` SHALL be sent from another generation's target (except the immediate re-send after `$AB`); no `$FD` SHALL be sent unless `vehicle-wake` allows it; every `$SY a b` SHALL have a = configured interval and b = 6.

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets (hold, plain, wake), generations, feature requests and controller boots (also split: serial port open, `$AT 00`, `$AB`, with frames buffered until `$AB`) are applied
- **THEN** every invariant holds, no pulse is sent while down or with a stale target, and no `$SY 165` or `$SY 0 x` is ever emitted, nor any `$FD` without a target that asks for a switch-off

#### Scenario: Random operation sequences with switch-offs
- **WHEN** the same inputs are applied with targets that ask for a switch-off of 10 s or 30 s
- **THEN** every invariant holds, each `$FD` is the next frame after a `$GS` answer that shows state 0xFE with the relay open, at most 50 ms after it, the relay of the controller is open when it processes it, and no `$FE` follows a `$FD` before the time asked

### Requirement: Link output invariants for the boot lock release
For any sequence of inputs, no `$SB` SHALL be sent while the target is hold, absent or of another generation, or a pause (exception: "A paused controller may be unlocked asleep"), after a received `$AT 00` with the boot-lock flag until that reboot is handled, or as a retry into a booting controller without a `$GS` answered since the unanswered `$SB`.

#### Scenario: Random operation sequences for the boot lock release
- **WHEN** random byte streams, ticks, targets (hold, plain, wake), generations, feature requests and controller boots (also split: serial port open, `$AT 00`, `$AB`, with frames buffered until `$AB`) are applied
- **THEN** this invariant holds

### Requirement: Robustness to hostile or broken input
The link SHALL never panic and SHALL use bounded memory for any received byte sequence and any order of core requests and timer ticks. Corrupt, unchecked and unsolicited frames SHALL be counted and dropped.

#### Scenario: Garbage stream
- **WHEN** 64 KiB of random bytes are delivered interleaved with timer ticks
- **THEN** the link does not panic, emits only well-formed frames, and its memory stays within its fixed buffers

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
When the boot lock was seen released and the resync `$GS`, or any `$AT` received since, shows the boot-lock flag 0x4000 again, Nova SHALL treat it as a controller reboot whose notice was lost: report it, clear the run command, send no `$SB` before the reboot is handled, and resync again. A link cut without such evidence SHALL keep the run command.

#### Scenario: Reboot during a link cut
- **WHEN** the boot lock was released, the link goes down, the controller reboots unseen with its boot lock enabled, and the link resyncs
- **THEN** a "controller rebooted (notice lost)" is reported and the run command of the previous boot is cleared

#### Scenario: Boot lock shown again by an `$AT`
- **WHEN** the boot lock was released and an `$AT` shows the boot-lock flag 0x4000 again, whether the link is down or synced
- **THEN** the run command of the previous boot is cleared, no `$SB` is sent, and the next status reading reports one "controller rebooted (notice lost)"

### Requirement: One energy read on request
The link SHALL offer one `$GU` read on request, for the installer energy import, sent only while synced and yielding to every control command like a poll. It SHALL answer with the controller's lifetime total in Wh, or a failure when the link is not up or the read fails after its retries. Apart from this request and the debug console, the link SHALL NOT send `$GU`.

#### Scenario: Read while synced
- **WHEN** an energy read is requested while synced and `$GU` answers `$OK 1800 400000`
- **THEN** the request is answered with 400000 Wh

#### Scenario: Read while the link is down
- **WHEN** an energy read is requested while the link is down
- **THEN** the request fails at once and no `$GU` is sent

#### Scenario: No periodic read
- **WHEN** the link stays synced for 600000 ms with no energy read requested and no console command
- **THEN** no `$GU` is sent

### Requirement: The controller voltage follows the effective voltage
While synced, Nova SHALL send `$SV` with the effective grid voltage when it differs by at least 1000 mV from the reference of the voltage check. A voltage outside 80000 to 480000 mV SHALL NOT be sent. No `$SV` SHALL be sent, until the next resync, after a `$SV` of the current controller boot was answered `$NK` with its sequence id, or after 3 consecutive synced `$SV` without a final answer.

#### Scenario: Measured voltage arrives
- **WHEN** the link is synced after a resync `$SV 229999` (nominal 230000 mV) accepted 40 s ago, and the effective voltage becomes a measured 236400 mV
- **THEN** `$SV 236400` is sent right after the next `$GG` reply that reports 229999 mV

#### Scenario: Small change
- **WHEN** the reference is an accepted `$SV 236400` and the effective voltage becomes 236900 mV
- **THEN** no `$SV` is sent

#### Scenario: Back to the nominal voltage
- **WHEN** the installer stores new MQTT settings while the reference is a measured 236400 mV and the nominal voltage is 230000 mV
- **THEN** `$SV 229999` is sent once the 30000 ms spacing allows

#### Scenario: Never-answered SV
- **WHEN** three synced `$SV 236400` in a row get no final answer while the polls are answered
- **THEN** no further `$SV` is sent and the voltage check is disabled until the next resync

#### Scenario: Voltmeter build
- **WHEN** the resync `$SV` of this controller boot was answered `$NK` with its sequence id
- **THEN** no `$SV` is sent until the next resync, whatever the effective voltage

### Requirement: Voltage re-sends are spaced and yield to control
A `$SV` sent while synced SHALL come at least 30000 ms after the previous `$SV`, the resync one included; the resync `$SV` itself is not delayed. A `$SV` that got no final answer SHALL be re-sent with the same value before any other value. Control commands, heartbeat pulses, `$SY` clears and `$SB` SHALL go before a due `$SV`.

#### Scenario: Rapid changes
- **WHEN** `$SV 236400` was accepted 10 s ago and the effective voltage becomes 240000 mV
- **THEN** `$SV 239999` (240000 mV minus 1 mV, a controller default) is sent 20 s later, unless the effective voltage moved back within 1000 mV of 236400 mV meanwhile

#### Scenario: Unanswered SV is re-sent unchanged
- **WHEN** `$SV 236400` timed out after a reference of 231000 and the effective voltage is now 240000 mV
- **THEN** the next `$SV`, at least 30000 ms after the timed-out one, is `$SV 236400`, and `$SV 239999` follows only after it got a final answer

#### Scenario: Control first
- **WHEN** a `$SV` and a `$SC 10 V` for a lowered target are both due
- **THEN** `$SC 10 V` is sent first

#### Scenario: Random voltage sequences
- **WHEN** random effective voltages (in and out of range), `$SV` answers (`$OK`, `$NK`, timeout), `$GG` readings, targets, link cuts and controller boots with and without `$AB` are applied
- **THEN** no `$SV` outside 80000 to 480000 mV or equal to 120000, 230000 or 240000 mV is sent, every `$SV` sent while synced comes at least 30000 ms after the previous `$SV` and directly after a `$GG` reply that matched, no `$SV` is sent while a control command, pulse, `$SY` clear or `$SB` is due, and the link output invariants still hold

### Requirement: The voltage sent is never a controller default
Nova SHALL NOT send `$SV` with 120000, 230000 or 240000 mV, the known controller boot defaults. When the effective voltage is one of them, Nova SHALL send it minus 1 mV, at resync and while synced, and the value sent SHALL be the reference of the voltage check. The energy meter SHALL keep the effective voltage.

#### Scenario: Whole-volt measured voltage
- **WHEN** the effective voltage becomes a measured 240000 mV and a re-send is due
- **THEN** `$SV 239999` is sent, and after its `$OK` a `$GG` of 239999 mV detects nothing while a `$GG` of 240000 mV is a lost reboot

#### Scenario: Nominal voltage at a default
- **WHEN** the nominal voltage is 230000 mV and no measured voltage exists at resync
- **THEN** the resync sends `$SV 229999` and the energy meter uses 230000 mV

### Requirement: A synced SV follows a matching GG
While synced, Nova SHALL send a `$SV` only as the next frame after a `$GG` reply whose voltage equals the reference or the unresolved value of the voltage check. A `$GG` reply that differs SHALL be handled as a lost reboot and no `$SV` SHALL follow it.

#### Scenario: Reboot just before a re-send
- **WHEN** a re-send of `$SV 236400` is due, the reference is 231000, and the controller reboots without `$AB` before the next `$GG`, which reports 240000 mV
- **THEN** the lost reboot is detected, no `$SV 236400` is sent before the resync, and the resync sends the effective voltage

#### Scenario: Window closed by a control command
- **WHEN** a `$GG` reply matched, a `$SV` is due and a `$SC` for a lowered target is due too
- **THEN** `$SC` is sent and the `$SV` waits for the next matching `$GG` reply

### Requirement: Voltage check loop breaker
When the voltage check alone, with no `$AB` and no `$GS` detector, reports 2 lost reboots within 60000 ms, Nova SHALL disable the voltage check for every later controller boot until Nova restarts, send no synced `$SV` while it is disabled, and expose the warning `voltage_check_disabled`.

#### Scenario: Controller does not echo SV
- **WHEN** every `$GG` reply reports 236000 mV after an accepted `$SV 236437`
- **THEN** after the second lost reboot reported within 60000 ms, the check stays disabled, no further lost reboot is reported from the voltage, and the warning `voltage_check_disabled` is exposed

#### Scenario: Two detections far apart
- **WHEN** the voltage check reports two lost reboots 10 min apart
- **THEN** the check stays enabled

### Requirement: The voltage check follows the accepted value
The reference of the voltage check SHALL be the value carried by the last `$SV` frame accepted in the current controller boot, whatever the effective voltage became while it waited. Only `$OK` or a `$NK` with its sequence id is a final answer; any other outcome SHALL make the frame's value count as matching, besides the reference, until a `$SV` gets a final answer. A `$SV` rejected with its sequence id after the resync SHALL disable the check until the next resync.

#### Scenario: Reading after the new value is accepted
- **WHEN** `$SV 236400` was accepted after a reference of 231000 and a `$GG` reply then reports 236400 mV
- **THEN** no reboot is detected

#### Scenario: Value changes while SV waits
- **WHEN** `$SV 236400` is in flight, the effective voltage becomes 240000 mV, then `$OK` answers the frame and a `$GG` reply reports 236400 mV
- **THEN** the reference is 236400 and no reboot is detected

#### Scenario: Reboot after a voltage change
- **WHEN** `$SV 236400` was accepted and a later `$GG` reply reports 240000 mV with no `$AB` received
- **THEN** a lost reboot is detected and handled as in "Lost reboot notices are detected"

#### Scenario: Timed-out SV
- **WHEN** `$SV 236400` timed out after a reference of 231000, and later `$GG` replies report 231000 or 236400 mV
- **THEN** no reboot is detected from either value

#### Scenario: Reboot after a timed-out SV
- **WHEN** `$SV 236400` timed out after a reference of 231000, and a later `$GG` reply reports 240000 mV with no `$AB` received
- **THEN** a lost reboot is detected

#### Scenario: Bare NAK on SV
- **WHEN** `$SV 236400` is answered `$NK` without a sequence id after a reference of 231000, and later `$GG` replies report 231000 or 236400 mV
- **THEN** no reboot is detected and the check stays enabled

#### Scenario: Rejected SV after the resync
- **WHEN** a `$SV 236400` sent while synced is answered `$NK` with its sequence id
- **THEN** the voltage check is disabled until the next resync and no reboot is detected from the `$GG` voltage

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

### Requirement: A refusal during a resync is asked twice
After a first `$NK` with the matching sequence id to a resync `$GV`, `$GY`, `$SY`, `$GE`, `$GC` or `$GS`, Nova SHALL send no resync command for 1000 ms, then the same command with a new sequence id. The second such `$NK` to that step SHALL be its final answer. Only the end of the step, a new resync, a controller reboot or a link down SHALL forget the first one; a timeout, an unreadable reply or a `$NK` without sequence id SHALL NOT.

#### Scenario: Late refusal of the previous Nova
- **WHEN** Nova restarts while the controller boots, the controller then answers `$NK :07` to a `$SV` of the previous Nova, and the new Nova waits for the answer to its own `$GV :07`
- **THEN** `$GV :08` is sent 1000 ms later, its `$OK` continues the resync, and "unsupported controller" is not reported

#### Scenario: Burst of late refusals
- **WHEN** `$GV :07`, or `$GY :07`, is pending and `$NK :07`, `$NK :08` and `$NK :09` arrive one line at a time within 500 ms
- **THEN** the last two are dropped, the command is sent again with `:08` 1000 ms after the first, and its `$OK` continues the resync

#### Scenario: Refusals with something in between
- **WHEN** the resync `$GE` is answered `$NK` with its sequence id, then gets no reply, or an unreadable `$OK`, then `$NK` with its sequence id again
- **THEN** "unsupported controller" is reported

#### Scenario: Refused probe
- **WHEN** the link is down and the `$GV` probe is answered `$NK` with its sequence id
- **THEN** the link is reported syncing, and `$GV` is sent again 1000 ms later

#### Scenario: Reboot while the repeat waits
- **WHEN** `$AB` arrives 300 ms after a first refusal
- **THEN** it is handled at once, and a refusal in the resync that follows is a first one

### Requirement: Run current re-sent after a reboot is bounded
The first run current re-sent after a controller reboot SHALL be the lowest of the target in force, the permitted current when the frame is taken (whole amps, rounded down) once the core has given one, and 6 A unless the link was synced with a fresh current-generation target. A retry SHALL be at most 6 A. Neither SHALL be under 6 A: a pause follows in the resync.

#### Scenario: Permitted current falls in the turn that learns of the reboot
- **WHEN** the target in force is 32 A, the controller reboots to its 32 A maximum, and the permitted current falls to 20 A in the turn that learns of it
- **THEN** `$SC 20 V` is the first frame sent, before `$GV`

#### Scenario: Permitted current falls under the minimum in that turn
- **WHEN** the target in force is 32 A, a `$GG` shows a reboot whose notice was lost, and the permitted current falls to 0 in the same turn
- **THEN** `$SC 6 V` is the first frame sent, and `$FS` is sent once the resync `$GS` shows no fault

#### Scenario: Permitted current rises in that turn
- **WHEN** the target in force is 16 A, `$AB` arrives, and the permitted current rises to 32 A in the same turn
- **THEN** `$SC 16 V` is the first frame sent, and `$SC 32 V` is sent only after the resync, with a target of the current generation

### Requirement: A refused feature write is told apart
A feature request SHALL end as "write refused by the controller" only when two `$FF` of it were answered `$NK` with the matching sequence id, with a fresh `$GE` between the two, and none was answered `$OK`. This outcome is distinct from every other failure, a refused `$GE` included, and the `$FF` SHALL NOT be sent again after it in the same sync generation.

#### Scenario: Write refused
- **WHEN** `$GE` shows the button enabled and two `$FF B 0` in a row are answered `$NK` with the matching sequence id
- **THEN** the request ends as "write refused by the controller" and no other `$FF` is sent

#### Scenario: Reading refused
- **WHEN** the `$GE` of the request is answered `$NK` with the matching sequence id
- **THEN** the request ends with another outcome than "write refused by the controller"

#### Scenario: Refused after a lost answer
- **WHEN** the first `$FF B 0` gets no answer, `$GE` still shows the button enabled, and the next two are answered `$NK` with the matching sequence id
- **THEN** the request ends as "write refused by the controller"

### Requirement: A feature write without a verdict is not "not followed"
A feature request SHALL end as "not followed" only when a `$FF` of it was answered `$OK`; with neither an `$OK` nor two refusals after its 3 attempts, and `$GE` still showing the old state, it SHALL end as failed.

#### Scenario: No answer to any write
- **WHEN** the three `$FF B 0` get no answer and `$GE` still shows the button enabled
- **THEN** the request ends as failed, not as "not followed"

#### Scenario: One false refusal
- **WHEN** a controller that has a button answers the first `$FF B 0` with `$NK` and the matching sequence id, because the frame was damaged on its way, and `$OK` to the next
- **THEN** the request ends as applied if `$GE` then shows the button disabled, as "not followed" if it never does

#### Scenario: Refused and acknowledged
- **WHEN** one of the first two `$FF B 0` is answered `$OK`, the others `$NK` with the matching sequence id, and `$GE` still shows the button enabled
- **THEN** the request ends as "not followed"

### Requirement: One path carries installer commands
The link SHALL hold at most one installer command, submitted with an unexpired installer grant. It SHALL send it only while synced, within 3000 ms of the request, after every safety command and any feature request in progress, and at most once. The restart of the controller takes the same place by the same rules; only its conditions and its end differ.

#### Scenario: Accepted
- **WHEN** `$FF P 1` is submitted with a live grant on a synced link without a vehicle
- **THEN** a `$GS` is sent, then `$FF P 1` once, and a resync follows

#### Scenario: Grant expired while waiting
- **WHEN** the grant expires before the frame can be sent
- **THEN** the frame is never sent and the command ends as refused

#### Scenario: Controller reboot while waiting
- **WHEN** the controller reboots after the command was submitted and before it was sent
- **THEN** the frame is never sent and the command ends as refused

#### Scenario: Button request in progress
- **WHEN** an installer command is submitted while `$FF B 0` waits for its answer
- **THEN** it is sent only after the button request ended

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets, controller boots and installer commands are applied
- **THEN** each accepted command gives at most one frame, never on a reading that shows a vehicle unless it is a restart that its own conditions accept, and every other link invariant holds

### Requirement: An installer command leaves right after a new state reading
The link SHALL send a `$GS` for the installer command, and the command SHALL be the frame right after its answer. If another frame goes first, `$GS` SHALL be sent again. The command SHALL leave only if this answer, and any `$AT` since, shows state 0x01 or 0xFE without the vehicle flag and with the boot lock released, or a case where the setting itself can block the controller. The service level and the restart have conditions of their own instead.

#### Scenario: Controller start before the write
- **WHEN** `$FF P 0` waits, the last reading allows it, and an `$AT` with state 0x00 arrives
- **THEN** it is a controller start: the command is dropped and nothing is written

#### Scenario: Safety command in between
- **WHEN** a lower current must be sent after the answer to the `$GS` and before `$FF P 1`
- **THEN** the current is sent, then a new `$GS`, then `$FF P 1`

#### Scenario: Plugged in after the reading
- **WHEN** an `$AT` with the vehicle flag arrives after the answer to the `$GS` and before `$FF P 1` is sent
- **THEN** `$FF P 1` is never sent and the command ends as refused

#### Scenario: Boot lock shown
- **WHEN** the answer to the `$GS` is state 0xFE with the boot lock and without the vehicle flag
- **THEN** `$FF P 1` is never sent, and `$FF P 0` would be

#### Scenario: Restart with a vehicle
- **WHEN** the answers to the `$GE` and the `$GS` of a restart show state 0x02 with the vehicle flag and no fault
- **THEN** `$FR` is sent, while `$FF P 1` would not be

### Requirement: Commands of the installer path
The installer path SHALL carry only `$FF P 0`, `$FF P 1`, `$SC <n>`, `$SC <n> M`, `$SL 1`, `$SL 2`, `$SA <scale> <offset>`, `$S0 0`, `$S0 1`, `$FC`, `$FR`, and `$FF <letter> <0|1>` for a safety check (`D`, `V`, `G`, `R`, `F`, `T`, `O`) or the boot lock (`L`). Any other installer command SHALL be refused when it is submitted: in particular `$SL A`, `$FO`, `$SY 165`, `$Z0` and `$FF E`.

#### Scenario: Command not carried
- **WHEN** the heartbeat acknowledgement is submitted with a live grant
- **THEN** it is refused and `$SY 165` is never sent

#### Scenario: Forbidden command
- **WHEN** any sequence of installer commands is submitted
- **THEN** no frame body is `SL A`, `SY 165` or `Z0`, or starts with `FO` or `FF E`

#### Scenario: Safety check without an installer command
- **WHEN** any sequence of link operations without an installer command is performed
- **THEN** no `$FF` frame for a safety check or the boot lock is sent, in either direction

### Requirement: The resync after an installer command is not a link cut
As soon as an installer command other than the restart ends, answered, refused or timed out, the link SHALL resync, with no poll in between. It SHALL report neither a link cut nor a controller reboot for it, and SHALL still take a boot lock shown again, or a boot report, as a controller reboot.

#### Scenario: Reply lost
- **WHEN** `$FF P 1` gets no answer within the reply timeout
- **THEN** the next frame is `$GV`

#### Scenario: Vehicle plugged in while asleep
- **WHEN** Nova pauses the charger and `$AT FE` with the vehicle flag arrives during this resync
- **THEN** no stop at the charger is recorded, and the charge starts when Nova ends its pause

#### Scenario: Controller restart during the write
- **WHEN** the boot lock was released, the controller restarts unseen during the write, and the `$GS` of the resync shows the boot lock again
- **THEN** a controller reboot is reported and handled

#### Scenario: Restart without a reply
- **WHEN** `$FR` gets no answer within the reply timeout
- **THEN** no resync starts for it, no failed attempt is counted, and the reboot is reported only when the controller starts

### Requirement: The resync after an installer command keeps the state of the charge
During this resync the heartbeat SHALL stay as verified before until `$GY` is answered, so that no gate closes. A wake of the controller first read after it SHALL NOT end a pause asked by the user. A feature, energy or console request in progress SHALL end as on a link loss. After it, the current and the run state of the target SHALL be applied again.

#### Scenario: Resume just before
- **WHEN** the user resumes after a stop at the charger and an installer command goes before `$FE`
- **THEN** `$FE` is sent after the resync and the stop is not recorded again

#### Scenario: Pause asked by the user
- **WHEN** the user has paused the charge and the first state read in the resync is 0x01
- **THEN** the pause stays and `$FS` is sent after the resync

#### Scenario: Restart that is not seen
- **WHEN** a controller with its boot lock off restarts during the write, with a target of 10 A
- **THEN** `$SC 10 V` is sent after the resync, whatever current was applied before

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

### Requirement: The current put back is confirmed
Only an answer that gives the current in force SHALL end this step. Any other answer, or none, SHALL count as a failed attempt, and `$SC 6 V` SHALL be sent before any other frame, until the link is down after 3 failed attempts in a row, the write included.

#### Scenario: Two answers lost
- **WHEN** `$SC 32` is answered and the next two frames are not
- **THEN** they are `$SC <x> V` then `$SC 6 V`, and the frame after them is `$SC 6 V`

#### Scenario: No answer at all
- **WHEN** neither `$SC 32` nor the next two frames are answered
- **THEN** the link is down and no pulse is sent

#### Scenario: Refused without a current
- **WHEN** `$SC <x> V` is answered by an `$NK` that gives no current
- **THEN** the next frame is `$SC 6 V`

### Requirement: Conditions of the writes that change the current
`$SC <n>`, `$SL 1` and `$SL 2` SHALL be sent only while the heartbeat is verified. `$SL 1` and `$SL 2` SHALL be sent only if the state read for the command is 0xFE, without the vehicle flag, with the boot lock released and without the delay timer flag 0x1000. Otherwise the command SHALL end as refused and nothing SHALL be written.

#### Scenario: Service level while ready
- **WHEN** `$SL 2` is submitted with a live grant and the state read is 0x01
- **THEN** `$SL 2` is never sent

#### Scenario: Asleep with the boot lock
- **WHEN** `$SL 2` is submitted with a live grant and the state read is 0xFE with the boot lock shown
- **THEN** `$SL 2` is never sent

#### Scenario: Delay timer set
- **WHEN** `$SL 2` is submitted with a live grant and the state read is 0xFE with the flag 0x1000
- **THEN** `$SL 2` is never sent

#### Scenario: Heartbeat not verified
- **WHEN** the controller refused `$SY` and `$SC 32` is submitted with a live grant
- **THEN** `$SC 32` is never sent

#### Scenario: Hardware maximum
- **WHEN** `$SC 40 M` is answered
- **THEN** the next frame is `$GV`, and no `$SC <x> V` is sent for it

### Requirement: A service level change is not a controller reboot
Between `$SL 1` or `$SL 2` and the `$SV` of the resync that follows, the link SHALL send no `$GG`, and SHALL NOT take the default voltage of the controller for a reboot. A `$AB` in that time SHALL still count as a reboot.

#### Scenario: Default voltage
- **WHEN** `$SL 2` is answered
- **THEN** no `$GG` is sent before `$SV`, and no controller reboot is reported

#### Scenario: Real reboot
- **WHEN** `$AB` arrives after `$SL 2` and before `$SV`
- **THEN** a controller reboot is reported and handled

### Requirement: Turning the boot lock on changes nothing until a restart
After `$FF L 1`, the link SHALL report no controller reboot and send no `$SB` until a reading shows the boot lock. From the next controller start on, the rules of the boot lock release SHALL apply.

#### Scenario: Turned on
- **WHEN** `$FF L 1` is answered and the readings still show the lock released
- **THEN** no reboot is reported and no `$SB` is sent

#### Scenario: Next start
- **WHEN** the controller then restarts with its lock shown, and the target is a run that may start
- **THEN** `$SB` is sent once, after the current and the voltage

### Requirement: Turning the boot lock off is not a reboot
While the boot lock is shown, `$FF L 0` SHALL be sent only if the state read for it is 0xFE without the vehicle flag. With the delay timer flag 0x1000, it SHALL NOT be sent. The link SHALL NOT take the change, or the lock still shown after it, for a controller reboot, and SHALL send `$SB` and `$FE` only by their usual rules.

#### Scenario: Turned off while asleep
- **WHEN** Nova is in Off and `$FF L 0` is answered in state 0xFE with the boot lock shown
- **THEN** no reboot is reported, no `$FE` is sent, `$SB` follows only by its usual rules, and the controller stays asleep

#### Scenario: Waiting awake
- **WHEN** `$FF L 0` is submitted with a live grant and the state read is 0x00 with the boot lock shown
- **THEN** `$FF L 0` is never sent

#### Scenario: Woken by the delay timer
- **WHEN** `$FF L 0` is submitted with a live grant and the state read is 0xFE with the boot lock and the flag 0x1000
- **THEN** `$FF L 0` is never sent

### Requirement: Calibration is read outside the resync
Nova SHALL read the current sensor calibration with `$GA` once after each sync and then every 300 s, as it reads the fault counters, never as a step of the resync. A refused or unanswered `$GA` SHALL NOT be sent again before the next period, and SHALL affect neither the sync nor the charge.

#### Scenario: Refused
- **WHEN** the controller answers `$GA` with `$NK`
- **THEN** the link stays synced, the target is applied as before and the calibration is not known

#### Scenario: Never answered
- **WHEN** the controller never answers `$GA` and answers everything else
- **THEN** the link does not go down, and `$GA` is sent once per period

### Requirement: The controller restart is an installer command
The link SHALL send `$FR` for an installer command only with an unexpired grant, once, as the frame right after the answers to a `$GE` then a `$GS` sent for it, within 3000 ms of the request, and at least 60 s after the last restart sent this way. It SHALL need neither a verified heartbeat nor a fresh target, and SHALL refuse it while a firmware update or a factory reset holds the charger.

#### Scenario: Heartbeat unavailable
- **WHEN** the heartbeat is unavailable, the controller is in state 0x01 and a restart is asked
- **THEN** `$FR` is sent right after the answer to `$GS`

#### Scenario: Second restart too soon
- **WHEN** a restart was sent 20 s ago and another is asked
- **THEN** it is refused as too soon with 40 s left, and nothing is sent

#### Scenario: Update started meanwhile
- **WHEN** a firmware update takes its hold after the request and before the frame
- **THEN** `$FR` is not sent

#### Scenario: Reading lost
- **WHEN** the `$GE` or the `$GS` of the restart gets no answer
- **THEN** `$FR` is not sent, and the refusal says that the state is not known

### Requirement: The controller is not restarted under a charge or a fault with a vehicle
`$FR` SHALL NOT be sent when that `$GS`, or an `$AT` since, shows state 0x03 or 0x04 or the relay flag 0x0040, nor, with the vehicle flag set, in a fault state or with the flag 0x0002 or 0x0080, nor in a state that Nova does not know. In 0x04 and with the vehicle flag, the refusal SHALL name the vehicle.

#### Scenario: Relay on
- **WHEN** `$GS` answers a sleeping state with the flag 0x0040 set
- **THEN** `$FR` is not sent

#### Scenario: Ground fault with a vehicle
- **WHEN** `$GS` answers 0x06 with the vehicle flag set
- **THEN** `$FR` is not sent, and the refusal names the vehicle

#### Scenario: Fault hidden by a pause
- **WHEN** `$GS` answers 0xFE with the vehicle flag and the flag 0x0080
- **THEN** `$FR` is not sent, and the refusal names the vehicle

#### Scenario: Ventilation asked
- **WHEN** `$GS` answers 0x04
- **THEN** `$FR` is not sent, and the refusal names the vehicle

#### Scenario: Failed start
- **WHEN** `$GS` answers 0x09 without the vehicle flag
- **THEN** `$FR` is sent

#### Scenario: Charge that starts after the reading
- **WHEN** an `$AT` with state 0x03 arrives after the answer to `$GS` and before the frame
- **THEN** `$FR` is not sent

#### Scenario: Overheating without a vehicle
- **WHEN** the controller is in 0x0A without a vehicle and answers once every 5 s, and a restart is asked
- **THEN** the request ends within its time limits, as refused if a reading is missing or the link is not synced, and the installer path is free again

### Requirement: A restart never hides a stuck relay
A stuck relay SHALL count as seen from any `$AB`, `$GS` or `$AT` that reports 0x08 until an `$AB` with another result or a state 0x01 or 0x02. In 0x08 or with a stuck relay seen, `$FR` SHALL be sent only if the `$GE` read for it shows the stuck relay check on. With this check off, 0x00, 0xFE and 0xFF SHALL be accepted only if this run of Nova heard an `$AB` and the flag 0x0002 is clear.

#### Scenario: Check on
- **WHEN** the state is 0x08 without the vehicle flag and the check is on
- **THEN** `$FR` is sent, and the controller tests the relay again

#### Scenario: Check off
- **WHEN** the state is 0x08 and the check is off
- **THEN** `$FR` is not sent, and the refusal names the stuck relay

#### Scenario: Check turned off on the controller's menu
- **WHEN** the last sync showed the check on, somebody turned it off on the controller's display, and the state is 0x08
- **THEN** the `$GE` of the restart shows it off, and `$FR` is not sent

#### Scenario: State overwritten
- **WHEN** the last `$AB` reported 0x08, a later `$FS` makes the state read 0xFE, and the check is off
- **THEN** `$FR` is not sent

#### Scenario: Nova restarted since
- **WHEN** the check is off, Nova restarted after the last `$AB`, and the state reads 0xFE
- **THEN** `$FR` is not sent, and the refusal names the stuck relay

#### Scenario: Nova restarted, charger ready
- **WHEN** the check is off, Nova restarted after the last `$AB`, and the state reads 0x01
- **THEN** `$FR` is sent

#### Scenario: Relay found stuck while running
- **WHEN** the check is off, the last `$AB` reported no fault, and `$GS` answers 0xFE with the flag 0x0002
- **THEN** `$FR` is not sent

### Requirement: The restart ends with the start of the controller
The restart SHALL be done when `$AB` arrives, or a reboot is detected, within 20 s of the frame, also when the start reports a failure. Otherwise its outcome SHALL be unknown. The missing reply to `$FR`, or a link that goes down meanwhile, SHALL NOT end the wait. The reboot SHALL be handled as any other. During the wait, a wake of the controller SHALL be taken for its start, never for the button.

#### Scenario: Slow start
- **WHEN** `$AB` arrives 14 s after `$FR`, after the link went down
- **THEN** the restart is done, and the link resyncs

#### Scenario: Vehicle plugged in, paused
- **WHEN** the controller is restarted while Nova pauses a connected vehicle, and starts without a fault
- **THEN** `$FS` is the first command after `$AB`

#### Scenario: Start not heard
- **WHEN** `$AB` is lost, the boot lock is off, Nova pauses a connected vehicle, and the controller is read awake within 20 s of `$FR`
- **THEN** the pause holds and `$FS` is sent

#### Scenario: Frame lost
- **WHEN** `$FR` is lost and no start is seen for 20 s
- **THEN** the outcome is unknown, `$FR` is not sent again, and control went on meanwhile

### Requirement: Nothing writes over the fault of a failed start
From the `$FR` of the installer to the end of the wait, `$FS`, and the `$FD` of the console, SHALL be sent only on a state whose `$GS` was sent after `$FR` and answered.

#### Scenario: Pause asked during a start that fails
- **WHEN** a pause is asked 2.5 s after `$FR`, the controller keeps the frames that it receives while it starts, and its start reports 0x08 or 0x09
- **THEN** no `$FS` writes over the fault, and Nova shows it

#### Scenario: Console during a start that fails
- **WHEN** `$FS` is typed on the console 1.5 s after `$FR`, its `$GS` is not answered, the start reports state 0x00, then 0x08
- **THEN** no `$FS` writes over the fault

### Requirement: An installer command that cannot be encoded is invalid
An installer command that cannot be encoded SHALL be refused as invalid when it is submitted, never as an expired grant, and nothing SHALL be sent for it, not even a reading.

#### Scenario: Current out of range
- **WHEN** a persistent maximum of 5 A is submitted with a live grant
- **THEN** it ends as invalid, and neither `$GS` nor `$SC 5` is sent

### Requirement: Display commands leave last
The link SHALL send `$F0`, `$FP` and `$FB` only while synced and when no other command, poll or console command can leave, at least 250 ms apart. The screen to show SHALL be the one in force when the frame is taken; an older one SHALL never be queued. While the vflags say that a menu of the controller is open (0x0800), the link SHALL send none of them.

#### Scenario: Pause during a redraw
- **WHEN** a pause is decided while both lines wait to be written
- **THEN** `$FS` is the next frame

#### Scenario: Poll due
- **WHEN** a poll is due while both lines wait to be written
- **THEN** the poll is the next frame

#### Scenario: Newer text
- **WHEN** the text changes twice before the first change is written
- **THEN** only the last text is written

#### Scenario: Screen that changes all the time
- **WHEN** random inputs are applied with a screen that changes on every turn
- **THEN** every invariant of the link holds, and no control frame waits more than one display exchange

#### Scenario: Menu open on the controller
- **WHEN** a `$GS` or an `$AT` shows the flag 0x0800, with or without a fault
- **THEN** no `$F0`, `$FP` or `$FB` is sent until a reading without it

### Requirement: Nova takes only the displays of known controllers
The link SHALL send `$F0 0`, `$FP` and `$FB` only to a controller whose version is known and is 8.2 or later. To any other it SHALL send `$F0 1` once per sync, whatever screen is asked for.

#### Scenario: Older controller
- **WHEN** a controller of version 8.1.1 is synced with a language chosen
- **THEN** `$F0 1` is sent, and never `$F0 0`, `$FP` or `$FB`

#### Scenario: Version not known
- **WHEN** the version is `D8.2.0` or cannot be read
- **THEN** the link does as with version 8.1.1

### Requirement: Only what differs is written
The link SHALL send only the characters and the colour that differ from what the controller acknowledged since the sync. Every 60 s it SHALL send again who writes, both lines and the colour while Nova writes the display.

#### Scenario: One figure changes
- **WHEN** the first line goes from 15.8 A to 15.2 A
- **THEN** one `$FP` with the character that changed is sent

#### Scenario: Nothing changes
- **WHEN** the screen stays the same for 50 s after it was written
- **THEN** no display command is sent

#### Scenario: Display taken back by the controller
- **WHEN** a reading shows that the controller's own menu is closed, which gives it its display back
- **THEN** `$F0 0`, both lines and the colour are sent again

### Requirement: A failed display command changes nothing else
After a display command that is refused or gets no answer, the link SHALL send no display command for 10 s, except the `$F0 1` of a fault, then write again what is not known to be shown. An answer to a display command, or its failure, SHALL neither add to the count of failures of the link nor reset it, and SHALL raise no warning.

#### Scenario: Display command without an answer
- **WHEN** a `$FP` gets no answer
- **THEN** the link stays up and the same characters are written again 10 s later

#### Scenario: Controller without a display
- **WHEN** the controller refuses every `$FP` and `$FB`
- **THEN** at most one of them is sent every 10 s, and the polls, the pulses and the charge go on as usual

#### Scenario: Dead link
- **WHEN** the controller stops answering while the screen changes all the time
- **THEN** the link is reported down at most 2000 ms later than without a display

### Requirement: The link gives the display back in a fault
From a reading of a fault state until a reading of another state, the link SHALL send no `$FP` and no `$FB`, and, if Nova writes the display, SHALL send `$F0 1` until it is acknowledged once: without waiting for the 10 s of an earlier failure, and again 2 s after its own failure, a refusal or the end of the wait for its answer. Then it SHALL take the display again.

#### Scenario: Fault after a failed command
- **WHEN** a `$FP` gets no answer and fault state 0x06 is read 1 s later
- **THEN** `$F0 1` is the next display command, without waiting for the end of the 10 s

#### Scenario: Answer lost in a fault
- **WHEN** this `$F0 1` gets no answer
- **THEN** it is sent again 2 s after the end of the wait for that answer

#### Scenario: Fault ends
- **WHEN** the fault ends
- **THEN** `$F0 0`, both lines and the colour are sent
