## MODIFIED Requirements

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

### Requirement: NAK with sequence id is a final answer
A `$NK` carrying the matching sequence id SHALL complete the command as rejected and SHALL NOT be retried or counted toward link-down. During resync a rejected `$GY` or `$SY` SHALL mark the heartbeat unavailable, a rejected `$SV` SHALL be skipped, and a rejected `$GV`, `$GE`, `$GC` or `$GS` SHALL report "unsupported controller".

#### Scenario: Controller without heartbeat supervision
- **WHEN** the resync `$GY` is answered `$NK :12`
- **THEN** "heartbeat unavailable" is reported, the resync continues with `$SV`, and the link is not reported down

#### Scenario: Controller with a voltmeter rejects SV
- **WHEN** the nominal voltage is 230000 mV and the resync `$SV 229999` is answered `$NK :13`
- **THEN** the resync continues with `$GE` and the voltage check for lost reboots is disabled

#### Scenario: Unsupported controller
- **WHEN** the resync `$GS` is answered `$NK :17`
- **THEN** "unsupported controller" is reported, no control command or pulse is sent, and the resync restarts only after an `$AB`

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

## ADDED Requirements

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
