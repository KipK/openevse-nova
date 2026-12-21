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
While synced, Nova SHALL send `$SV` with the effective grid voltage when it differs by at least 1000 mV from the last value sent with `$SV`, and no sooner than 30000 ms after the previous `$SV`. A voltage outside 80000 to 480000 mV SHALL NOT be sent. No `$SV` SHALL be sent in a controller boot whose resync `$SV` was rejected.

#### Scenario: Measured voltage arrives
- **WHEN** the link is synced after a resync `$SV 230000` accepted 40 s ago, and the effective voltage becomes a measured 236400 mV
- **THEN** `$SV 236400` is sent

#### Scenario: Small change
- **WHEN** the last `$SV` sent was 236400 and the effective voltage becomes 236900 mV
- **THEN** no `$SV` is sent

#### Scenario: Rapid changes
- **WHEN** `$SV 236400` was sent 10 s ago and the effective voltage becomes 240000 mV
- **THEN** `$SV 240000` is sent 20 s later, unless the effective voltage moved back within 1000 mV of 236400 mV meanwhile

#### Scenario: Back to the nominal voltage
- **WHEN** the installer stores new MQTT settings while the last `$SV` sent was a measured 236400 mV and the nominal voltage is 230000 mV
- **THEN** `$SV 230000` is sent once the 30000 ms spacing allows

#### Scenario: Voltmeter build
- **WHEN** the resync `$SV` of this controller boot was answered `$NK`
- **THEN** no `$SV` is sent until the next resync, whatever the effective voltage

### Requirement: The voltage check follows the accepted value
The reference of the lost-reboot voltage check SHALL be the value of the last `$SV` the controller accepted in the current controller boot. While a `$SV` that changes the value has no final answer, both the previous reference and the value sent SHALL count as matching. A `$SV` that times out SHALL keep both values matching until a later `$SV` is accepted. A `$SV` rejected after the resync SHALL disable the check until the next resync.

#### Scenario: Reading after the new value is accepted
- **WHEN** `$SV 236400` was accepted after a reference of 230000 and a `$GG` reply then reports 236400 mV
- **THEN** no reboot is detected

#### Scenario: Reboot after a voltage change
- **WHEN** `$SV 236400` was accepted and a later `$GG` reply reports 240000 mV with no `$AB` received
- **THEN** a lost reboot is detected and handled as in "Lost reboot notices are detected"

#### Scenario: Timed-out SV
- **WHEN** `$SV 236400` timed out after a reference of 230000, and later `$GG` replies report 230000 or 236400 mV
- **THEN** no reboot is detected from either value

#### Scenario: Rejected SV after the resync
- **WHEN** a `$SV 236400` sent while synced is answered `$NK`
- **THEN** the voltage check is disabled until the next resync and no reboot is detected from the `$GG` voltage
