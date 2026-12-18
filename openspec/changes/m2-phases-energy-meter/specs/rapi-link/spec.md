# Spec Delta

## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: Polling schedule
While synced, Nova SHALL poll `$GG` every 1000 ms, `$GS` every 5000 ms, `$GP` every 30000 ms, and `$GC` every 5000 ms in states 0x02/0x03 and every 30000 ms otherwise, plus on every state change between unplugged and plugged. Polls SHALL yield to every other command.

#### Scenario: Vehicle plugged in
- **WHEN** an `$AT` reports a change from state 0x01 to 0x02
- **THEN** `$GC` is sent before the next scheduled `$GC` poll

### Requirement: Controller snapshot with observation times
Nova SHALL expose the latest controller values (state, vflags, current mA, voltage mV, temperatures, controller maximum A, cable cap A when known, variant, heartbeat availability, sync generation), each with the monotonic time in ms of its last observation.

#### Scenario: Value ages while the link is down
- **WHEN** the link goes down at t = 100000 ms
- **THEN** every snapshot value keeps its last observation time, which is at most 100000 ms

#### Scenario: Cable cap attribution
- **WHEN** PP auto-ampacity is active, the state is 0x02 or 0x03, and `$GC` reports a maximum of 20 A below the 32 A seen while unplugged
- **THEN** the snapshot reports a cable cap of 20 A and a controller maximum of 32 A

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

### Requirement: Reboot during a link cut
When the boot lock was seen released and the resync `$GS`, or any `$AT` received since, shows the boot-lock flag 0x4000 again, Nova SHALL treat it as a controller reboot whose notice was lost: report it, clear the run command, send no `$SB` before the reboot is handled, and resync again. A link cut without such evidence SHALL keep the run command.

#### Scenario: Reboot during a link cut
- **WHEN** the boot lock was released, the link goes down, the controller reboots unseen with its boot lock enabled, and the link resyncs
- **THEN** a "controller rebooted (notice lost)" is reported and the run command of the previous boot is cleared

#### Scenario: Boot lock shown again by an `$AT`
- **WHEN** the boot lock was released and an `$AT` shows the boot-lock flag 0x4000 again, whether the link is down or synced
- **THEN** the run command of the previous boot is cleared, no `$SB` is sent, and the next status reading reports one "controller rebooted (notice lost)"
