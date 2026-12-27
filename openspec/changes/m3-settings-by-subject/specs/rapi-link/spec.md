## ADDED Requirements

### Requirement: The controller restart is an installer command
The link SHALL send `$FR` for an installer command only with an unexpired grant, once, as the frame right after the answer to a `$GS` sent for it, within 3000 ms of the request, and at least 60 s after the last run or restart command of the console or the last restart. It SHALL need neither a verified heartbeat nor a fresh target, and SHALL refuse it while a firmware update or a factory reset holds the charger.

#### Scenario: Heartbeat unavailable
- **WHEN** the heartbeat is unavailable, the controller is in state 0x01 and a restart is asked
- **THEN** `$FR` is sent right after the answer to `$GS`

#### Scenario: Second restart too soon
- **WHEN** a restart was sent 20 s ago and another is asked
- **THEN** it is refused as too soon with 40 s left, and nothing is sent

#### Scenario: Update started meanwhile
- **WHEN** a firmware update takes its hold after the request and before the frame
- **THEN** `$FR` is not sent

### Requirement: The controller is not restarted under a charge or a fault with a vehicle
`$FR` SHALL NOT be sent when that `$GS`, or an `$AT` since, shows state 0x03 or 0x04 or the relay flag 0x0040, nor in a fault state with the vehicle flag set, nor in a state that Nova does not know.

#### Scenario: Relay on
- **WHEN** `$GS` answers a sleeping state with the flag 0x0040 set
- **THEN** `$FR` is not sent

#### Scenario: Ground fault with a vehicle
- **WHEN** `$GS` answers 0x06 with the vehicle flag set
- **THEN** `$FR` is not sent, and the refusal names the vehicle

#### Scenario: Failed start
- **WHEN** `$GS` answers 0x09 without the vehicle flag
- **THEN** `$FR` is sent

#### Scenario: Charge that starts after the reading
- **WHEN** an `$AT` with state 0x03 arrives after the answer to `$GS` and before the frame
- **THEN** `$FR` is not sent

### Requirement: A restart never hides a stuck relay
While the state is 0x08, or the last start reported 0x08, `$FR` SHALL be sent only if the last flags read show the stuck relay check on.

#### Scenario: Check on
- **WHEN** the state is 0x08 without the vehicle flag and the check is on
- **THEN** `$FR` is sent, and the controller tests the relay again

#### Scenario: Check off
- **WHEN** the state is 0x08 and the check is off or was not read
- **THEN** `$FR` is not sent, and the refusal names the stuck relay

#### Scenario: State overwritten
- **WHEN** the last `$AB` reported 0x08, a later `$FS` makes the state read 0xFE, and the check is off
- **THEN** `$FR` is not sent

### Requirement: The restart ends with the start of the controller
The restart SHALL be done when `$AB` arrives, or a reboot is detected, within 20 s of the frame, also when the start reports a failure. Otherwise its outcome SHALL be unknown. A link that goes down meanwhile SHALL NOT end the wait. The reboot SHALL be handled as any other.

#### Scenario: Slow start
- **WHEN** `$AB` arrives 14 s after `$FR`, after the link went down
- **THEN** the restart is done, and the link resyncs

#### Scenario: Vehicle plugged in, paused
- **WHEN** the controller is restarted while Nova pauses a connected vehicle, and starts without a fault
- **THEN** `$FS` is the first command after `$AB`

#### Scenario: Frame lost
- **WHEN** `$FR` is lost and no start is seen for 20 s
- **THEN** the outcome is unknown, `$FR` is not sent again, and control went on meanwhile
