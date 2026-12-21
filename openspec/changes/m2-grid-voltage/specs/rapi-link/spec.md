## MODIFIED Requirements

### Requirement: Lost reboot notices are detected
While synced, Nova SHALL treat as a controller reboot, handled like `$AB` except that a pause target is re-sent as `$SC 6 V` (`$FS` only after the resync `$GS`): vflag 0x4000 set after the boot lock was released; a `$GG` voltage different from the reference of the voltage check, while that check is enabled; or a `$GS` elapsed time that decreased between two polls both in state 0x03 with no other state observed in between.

#### Scenario: Reboot notice lost with boot lock enabled
- **WHEN** the link is synced with the boot lock released and a `$GS` reply shows vflags with bit 0x4000 set
- **THEN** the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Reboot notice lost with boot lock disabled
- **WHEN** the last accepted `$SV` is 230000 and a `$GG` reply reports 240000 mV
- **THEN** the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Reboot notice lost with a pause target
- **WHEN** the target in force is "pause", the last accepted `$SV` is 230000 and a `$GG` reply reports 240000 mV
- **THEN** `$SC 6 V` then `$GV` are sent, and `$FS` is sent only after the resync `$GS` shows no fault

#### Scenario: Elapsed charge time resets
- **WHEN** two consecutive `$GS` replies in state 0x03 report elapsed times 1200 s then 3 s, with no `$AT` in between
- **THEN** the link re-sends the target in force and restarts the resync from `$GV`

#### Scenario: Voltage check is blind at the controller default
- **WHEN** the last accepted `$SV` is 240000 mV and the controller reboots without a `$AB` reaching Nova
- **THEN** the voltage check does not fire, and the 5 s `$GC` poll with the above-target correction still brings the current back to the target

#### Scenario: Unplug and replug is not a reboot
- **WHEN** `$GS` reports state 0x03 with 1200 s, then `$AT` reports state 0x01 and 0x03, then `$GS` reports 0x03 with 3 s
- **THEN** the link does not treat it as a controller reboot

### Requirement: Resync sequence
On Nova start, after a controller reboot and when the link recovers, Nova SHALL send in order `$GV`, `$GY`, `$SY <interval> 6` only when the `$GY` interval or fallback differ from the configured values, `$SV` with the effective grid voltage (`grid-measurement`), `$GE`, `$GC`, `$GS`, then report the link synced with a new sync generation number.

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
While synced, Nova SHALL send `$SV` with the effective grid voltage when it differs by at least 1000 mV from the reference of the voltage check. A voltage outside 80000 to 480000 mV SHALL NOT be sent. No `$SV` SHALL be sent after a `$SV` of the current controller boot was rejected, until the next resync.

#### Scenario: Measured voltage arrives
- **WHEN** the link is synced after a resync `$SV 230000` accepted 40 s ago, and the effective voltage becomes a measured 236400 mV
- **THEN** `$SV 236400` is sent

#### Scenario: Small change
- **WHEN** the reference is an accepted `$SV 236400` and the effective voltage becomes 236900 mV
- **THEN** no `$SV` is sent

#### Scenario: Back to the nominal voltage
- **WHEN** the installer stores new MQTT settings while the reference is a measured 236400 mV and the nominal voltage is 230000 mV
- **THEN** `$SV 230000` is sent once the 30000 ms spacing allows

#### Scenario: Voltmeter build
- **WHEN** the resync `$SV` of this controller boot was answered `$NK`
- **THEN** no `$SV` is sent until the next resync, whatever the effective voltage

### Requirement: Voltage re-sends are spaced and yield to control
A `$SV` sent while synced SHALL come at least 30000 ms after the previous `$SV`, the resync one included; the resync `$SV` itself is not delayed. A `$SV` that got no final answer SHALL be re-sent with the same value before any other value. Control commands, heartbeat pulses and `$SB` SHALL go before a due `$SV`.

#### Scenario: Rapid changes
- **WHEN** `$SV 236400` was accepted 10 s ago and the effective voltage becomes 240000 mV
- **THEN** `$SV 240000` is sent 20 s later, unless the effective voltage moved back within 1000 mV of 236400 mV meanwhile

#### Scenario: Unanswered SV is re-sent unchanged
- **WHEN** `$SV 236400` timed out after a reference of 230000 and the effective voltage is now 240000 mV
- **THEN** the next `$SV`, at least 30000 ms after the timed-out one, is `$SV 236400`, and `$SV 240000` follows only after it got a final answer

#### Scenario: Control first
- **WHEN** a `$SV` and a `$SC 10 V` for a lowered target are both due
- **THEN** `$SC 10 V` is sent first

#### Scenario: Random voltage sequences
- **WHEN** random effective voltages (in and out of range), `$SV` answers (`$OK`, `$NK`, timeout), `$GG` readings, targets, link cuts and controller boots with and without `$AB` are applied
- **THEN** no `$SV` outside 80000 to 480000 mV is sent, every `$SV` sent while synced comes at least 30000 ms after the previous `$SV`, and the link output invariants still hold

### Requirement: The voltage check follows the accepted value
The reference of the lost-reboot voltage check SHALL be the value carried by the last `$SV` frame the controller accepted in the current controller boot, whatever the effective voltage became while that frame waited for its answer. A `$SV` that timed out SHALL make its value count as matching, besides the reference, until a `$SV` gets a final answer. A `$SV` rejected after the resync SHALL disable the check until the next resync.

#### Scenario: Reading after the new value is accepted
- **WHEN** `$SV 236400` was accepted after a reference of 230000 and a `$GG` reply then reports 236400 mV
- **THEN** no reboot is detected

#### Scenario: Value changes while SV waits
- **WHEN** `$SV 236400` is in flight, the effective voltage becomes 240000 mV, then `$OK` answers the frame and a `$GG` reply reports 236400 mV
- **THEN** the reference is 236400 and no reboot is detected

#### Scenario: Reboot after a voltage change
- **WHEN** `$SV 236400` was accepted and a later `$GG` reply reports 240000 mV with no `$AB` received
- **THEN** a lost reboot is detected and handled as in "Lost reboot notices are detected"

#### Scenario: Timed-out SV
- **WHEN** `$SV 236400` timed out after a reference of 230000, and later `$GG` replies report 230000 or 236400 mV
- **THEN** no reboot is detected from either value

#### Scenario: Reboot after a timed-out SV
- **WHEN** `$SV 236400` timed out after a reference of 230000, and a later `$GG` reply reports 240000 mV with no `$AB` received
- **THEN** a lost reboot is detected

#### Scenario: Rejected SV after the resync
- **WHEN** a `$SV 236400` sent while synced is answered `$NK`
- **THEN** the voltage check is disabled until the next resync and no reboot is detected from the `$GG` voltage
