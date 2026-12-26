## MODIFIED Requirements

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

## ADDED Requirements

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
