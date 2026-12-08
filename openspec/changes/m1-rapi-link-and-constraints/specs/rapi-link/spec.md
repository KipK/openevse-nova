# Spec Delta

## Purpose

Defines how Nova owns and drives the RAPI link to the OpenEVSE controller: one serialised conversation, recovery from timeouts, corruption and controller reboots, heartbeat supervision, polling, and reconciliation of the controller's current and run state with the target decided by the domain core.

## ADDED Requirements

### Requirement: Single link owner and single command in flight
Nova SHALL route every RAPI command through one link component, and that component SHALL have at most one command awaiting a reply at any time. A command SHALL be transmitted only after the previous one has completed, failed or been abandoned.

#### Scenario: Second command waits
- **WHEN** `$GS` is awaiting its reply and a `$GG` poll becomes due
- **THEN** no bytes for `$GG` are emitted until `$GS` completes, fails or is abandoned

### Requirement: Timeout and bounded retry with a fresh sequence id
A command without a matching reply within 2000 ms SHALL be re-sent with a new sequence id, up to 3 attempts in total. A reply carrying the sequence id of an earlier attempt SHALL be discarded as stale. After the last attempt times out the command SHALL fail with reason "timeout".

#### Scenario: Retry uses a new sequence id
- **WHEN** `$GS :10` gets no reply within 2000 ms
- **THEN** `$GS` is re-sent with sequence id `:11`

#### Scenario: Late reply to an abandoned attempt
- **WHEN** `$GS :11` is pending and `$OK 01 0 01 0000 :10` arrives
- **THEN** the frame is discarded and `$GS :11` stays pending

#### Scenario: All attempts time out
- **WHEN** three attempts of the same command each get no reply within 2000 ms
- **THEN** the command fails with reason "timeout" and the link is reported down

### Requirement: Checksum-error reply rejects the in-flight command
A `$NK` without sequence id SHALL reject the in-flight command as one failed attempt. Idempotent commands SHALL then be retried within the attempt budget; EEPROM-writing commands SHALL follow the read-verify rule instead.

#### Scenario: Bare NAK on a current command
- **WHEN** `$SC 16 V :20` is pending and `$NK^XX` arrives
- **THEN** the attempt counts as failed and `$SC 16 V` is re-sent with a new sequence id

### Requirement: EEPROM-writing commands are read-verified, never retried blindly
Nova SHALL send `$FF <letter> <0|1>` only after a fresh `$GE` shows the feature in the other state. After a timeout or rejection of `$FF`, Nova SHALL re-read `$GE` and re-send only if the flag still differs, within the attempt budget.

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
Nova SHALL map `$GE` flag bits and `$FF` letters per controller generation and SHALL reject, without sending, a feature the detected variant does not support or any feature change on an unknown variant.

#### Scenario: Boot-lock feature on v8.2
- **WHEN** the controller reports `8.2.3.T2` and the core requests the boot-lock feature
- **THEN** the request is rejected with reason "unsupported by controller" and no frame is emitted

#### Scenario: Bit 0x0040 on each generation
- **WHEN** `$GE` reports flags `0040`
- **THEN** it is read as auto-start disabled on a v8 controller and as PP auto-ampacity enabled on a v9 controller

### Requirement: Disabled safety checks are reported
After every resync Nova SHALL report each controller safety check that `$GE` shows as disabled (diode, vent, ground, stuck relay, GFI self-test, temperature, and on v9 over-current and boot lock). Nova SHALL NOT change them automatically.

#### Scenario: Ground check disabled on the controller
- **WHEN** `$GE` reports the ground-check-disabled bit 0x0008 during resync
- **THEN** a "safety check disabled: ground" warning is reported and no `$FF` frame is emitted

### Requirement: Controller reboot fails the in-flight command and starts a resync
On `$AB`, or when a poll shows the boot-lock flag 0x4000 while synced and Nova did not set it (lost `$AB`), Nova SHALL fail the in-flight command with reason "controller rebooted", mark every applied setting unknown and start a resync. An `$AB` during a resync SHALL restart it. A POST-failure postcode (07, 08, 09, 11) SHALL be reported as a controller fault.

#### Scenario: Reboot notice lost
- **WHEN** the link is synced with the boot lock released and a `$GS` reply shows vflags with bit 0x4000 set
- **THEN** the link treats it as a controller reboot and restarts the resync from `$GV`

#### Scenario: Reboot while a command is pending
- **WHEN** `$GG :30` is pending and `$AB 00 9.0.0.core` arrives
- **THEN** `$GG :30` fails with reason "controller rebooted" and the resync begins with `$GV`

#### Scenario: POST failure at boot
- **WHEN** `$AB 08 9.0.0.core` arrives
- **THEN** a controller fault "POST failed (08)" is reported and the resync still begins

### Requirement: Resync sequence
On Nova start, after `$AB` and when the link recovers, Nova SHALL send in order `$GV`, `$GY`, `$SY <interval> 6`, `$SV <voltage_mV>`, `$GE`, `$GC`, `$GS`, then report the link as synced. No current, run-state or boot-lock command SHALL be sent before the link is synced.

#### Scenario: Nova starts while the controller is charging
- **WHEN** Nova starts and the controller reports state 0x03 (charging)
- **THEN** the resync completes without `$SC`, `$FS`, `$FE` or `$SB` and charging is not assumed to have stopped

#### Scenario: Resync step fails
- **WHEN** `$GE` times out on every attempt during a resync
- **THEN** the link is reported down and the resync restarts from `$GV` once a frame is received again

### Requirement: Missed heartbeat during a Nova outage is detected
During resync Nova SHALL read `$GY` before reconfiguring the heartbeat and SHALL report a "heartbeat missed while Nova was away" event when the trigger field is 2.

#### Scenario: Controller fell back while Nova was rebooting
- **WHEN** the resync `$GY` reply is `$OK 30 6 2`
- **THEN** a heartbeat-missed event is reported and `$SY 30 6` is sent next

### Requirement: Heartbeat configuration is verified
The `$SY <interval> 6` reply SHALL echo the configured interval (1 to 60 s) and 6 A. Otherwise, or on `$NK`, Nova SHALL report "heartbeat unavailable" and keep the charging gate closed.

#### Scenario: Controller without heartbeat supervision
- **WHEN** the reply to `$SY 30 6` is `$NK`
- **THEN** "heartbeat unavailable" is reported and the boot lock is not released

### Requirement: Boot lock is released last
When `$GS` shows the boot-lock flag 0x4000, Nova SHALL send `$SB` only after the heartbeat is configured, the voltage is set, and the current target and run state have been applied. Without a target from the core, `$SB` SHALL NOT be sent.

#### Scenario: Controller rebooted mid-session
- **WHEN** the resync after `$AB` shows boot lock and the core target is "run at 16 A"
- **THEN** Nova sends `$SC 16 V`, then `$SB`, and no `$SB` precedes `$SC`

#### Scenario: No target yet
- **WHEN** the link is synced, the boot-lock flag is set and the core has not provided a target
- **THEN** no `$SB` is sent and the controller stays locked

#### Scenario: Boot lock release refused
- **WHEN** the reply to `$SB` is `$OK 1`
- **THEN** "boot lock release refused (controller fault)" is reported and `$SB` is retried only after a later `$GS` shows no fault

### Requirement: Heartbeat pulses prove a live control loop
While the link is synced and the core target was refreshed within the last 10000 ms, Nova SHALL send `$SY` every interval/3. When the link is down or the target is stale, Nova SHALL stop pulsing so the controller falls back to 6 A.

#### Scenario: Pulse period
- **WHEN** the heartbeat interval is 30 s and the link is healthy
- **THEN** a `$SY` pulse is sent every 10000 ms (±1 poll slot)

#### Scenario: Control loop stalled
- **WHEN** the core has not refreshed the target for 10000 ms
- **THEN** no further `$SY` pulse is sent and a "target stale" warning is reported

#### Scenario: Link down
- **WHEN** the link is reported down
- **THEN** no `$SY` pulse is sent until the next resync completes

### Requirement: Missed pulse is cleared without raising the current
When a `$SY` pulse is answered with `$NK`, Nova SHALL report a heartbeat-missed event, re-send `$SY <interval> 6` and then re-apply the current target. Nova SHALL NOT send `$SY 165`.

#### Scenario: Missed pulse while Nova is alive
- **WHEN** the reply to a `$SY` pulse is `$NK 30 6 2`
- **THEN** Nova sends `$SY 30 6`, then `$SC <target> V`, and never `$SY 165`

### Requirement: Current target reconciliation
Nova SHALL keep the controller current equal to the core target using `$SC <n> V`, with n in whole amps. It SHALL send it when the target changes, after `$AB` or a missed pulse, and when an observed capacity (`$AT`, `$GC`) differs from the target while the target is within the controller maximum.

#### Scenario: User lowers the limit during charge
- **WHEN** the target changes from 16 A to 10 A while `$GG` and `$GU` polls are due
- **THEN** `$SC 10 V` is the next command sent, ahead of the polls

#### Scenario: Controller capacity above target
- **WHEN** the target is 10 A and an `$AT` reports capacity 16 A
- **THEN** `$SC 10 V` is sent as the next command

#### Scenario: Request above the controller maximum
- **WHEN** the target is 32 A and `$SC 32 V` is answered `$NK 20`
- **THEN** the applied current 20 A is reported and `$SC` is not re-sent until the target or the controller maximum changes

### Requirement: Reconciliation re-sends are rate-limited
For an unchanged target, Nova SHALL re-send `$SC` or `$FS`/`$FE` because of an observed mismatch at most once per 1000 ms. A target change SHALL be sent without waiting.

#### Scenario: Flood of mismatching state reports
- **WHEN** the target is 10 A and 50 `$AT` frames reporting 16 A arrive within 1000 ms
- **THEN** at most one `$SC 10 V` is sent in that 1000 ms window

### Requirement: Run state reconciliation
Nova SHALL pause with `$FS` and resume with `$FE` to match the core's run/pause target, using the controller state from `$GS`/`$AT`. Nova SHALL NOT send `$FD` in normal operation and SHALL NOT attempt to clear a controller fault.

#### Scenario: Pause requested
- **WHEN** the target becomes "pause" and the controller state is 0x03
- **THEN** `$FS` is sent and `$FD` is never sent

#### Scenario: Controller fault
- **WHEN** `$GS` reports a fault state (0x04 to 0x0B or 0x0E to 0x11)
- **THEN** the fault is reported and no command is sent to clear it

### Requirement: Polling schedule
While synced, Nova SHALL poll `$GG` every 1000 ms, `$GS` every 5000 ms, `$GU` every 10000 ms, `$GC` and `$GP` every 30000 ms, and `$GC` again on every state change between unplugged and plugged. Polls SHALL yield to resync, target and heartbeat commands.

#### Scenario: Vehicle plugged in
- **WHEN** an `$AT` reports a change from state 0x01 to 0x02
- **THEN** `$GC` is sent before the next scheduled `$GC` poll

### Requirement: Controller snapshot with observation times
Nova SHALL expose the latest controller values (state, vflags, current mA, voltage mV, session energy, temperatures, controller maximum A, cable cap A when known, variant, heartbeat status), each with the monotonic time in ms when it was last observed.

#### Scenario: Value ages while the link is down
- **WHEN** the link goes down at t = 100000 ms
- **THEN** every snapshot value keeps its last observation time, which is at most 100000 ms

#### Scenario: Cable cap attribution
- **WHEN** PP auto-ampacity is active, the state is 0x02 or 0x03, and `$GC` reports a maximum of 20 A below the 32 A seen while unplugged
- **THEN** the snapshot reports a cable cap of 20 A and a controller maximum of 32 A

### Requirement: Link health
Nova SHALL report the link as syncing, up or down. While down it SHALL send only a `$GV` probe every 5000 ms and SHALL start a full resync on the first valid frame received.

#### Scenario: Link restored
- **WHEN** the link is down and a valid `$OK` reply to the `$GV` probe arrives
- **THEN** the link is reported syncing and the resync sequence continues with `$GY`

### Requirement: Installer-only commands are not reachable through the link
The link SHALL offer no operation that emits persistent `$SC <n>`, `$SC <n> M`, `$FF <safety> 0`, `$Z0`, `$FF E` or `$FC`, even if the codec is built with installer-only commands.

#### Scenario: Codec built with installer commands
- **WHEN** the codec is compiled with installer commands and any sequence of link operations is performed
- **THEN** no emitted frame body starts with `SC` and ends with `M`, and no `SC <n>` frame without `V` is emitted

### Requirement: Robustness to hostile or broken input
The link SHALL never panic and SHALL use bounded memory for any received byte sequence and any order of core requests and timer ticks. Corrupt, unchecked and unsolicited frames SHALL be counted and dropped.

#### Scenario: Garbage stream
- **WHEN** 64 KiB of random bytes are delivered interleaved with timer ticks
- **THEN** the link does not panic, emits only well-formed frames, and its memory stays within its fixed buffers
