# Spec Delta

## MODIFIED Requirements

### Requirement: Current caps are min-combined
The permitted current SHALL be the minimum, in mA, of every active cap: installer maximum, controller maximum, cable cap, user limit, comms-loss fallback and load shedding. No source SHALL be able to override another by priority.

#### Scenario: Most restrictive cap wins
- **WHEN** the installer maximum is 32000 mA, the cable cap 20000 mA and the user limit 16000 mA
- **THEN** the permitted current is 16000 mA

#### Scenario: Optional cap absent
- **WHEN** no cable cap is reported (unplugged or PP not active) and the other caps are 32000 mA and 16000 mA
- **THEN** the permitted current is 16000 mA

#### Scenario: Load shedding below the user limit
- **WHEN** the user limit is 16000 mA and the load shedding cap is 11000 mA
- **THEN** the permitted current is 11000 mA with binding source "load shedding"

### Requirement: Permission gates are AND-ed
Charging SHALL be allowed only when every gate is open. Gates: mode Off, controller fault, heartbeat unavailable, unsupported controller, installer configuration invalid, permitted current below 6000 mA, firmware update, load shedding. Every closed gate SHALL be reported. No cap or request SHALL reopen a closed gate.

#### Scenario: Mode Off and controller fault together
- **WHEN** the mode is Off and the controller reports a GFCI fault
- **THEN** charging is not allowed and both closed gates are reported

#### Scenario: Higher user limit does not reopen a gate
- **WHEN** the mode is Off and the user raises the limit to 32000 mA
- **THEN** charging is still not allowed

#### Scenario: Firmware update gate
- **WHEN** a firmware update hold is in force and every other gate is open
- **THEN** charging is not allowed, the target is pause, and the closed gate "firmware update" is reported

#### Scenario: Load shedding stop
- **WHEN** the load shedding fallback `stop` is in force and every other gate is open
- **THEN** charging is not allowed, the target is pause, and the closed gate "load shedding" is reported

## ADDED Requirements

### Requirement: The load shedding cap ages towards its fallback
The load shedding cap SHALL be fresh at its applied value while every input it needs is live, and stale at its fallback value otherwise: 0 mA with the gate "load shedding" closed for the fallback `stop`, or the lower of 6000 mA and the last applied value for the fallback `min`. It SHALL be absent while shedding is disabled. It SHALL be last in the tie order.

#### Scenario: Fallback min after a low cap
- **WHEN** the applied load shedding cap was 4000 mA and the fallback `min` starts
- **THEN** the load shedding cap is 4000 mA with status "stale" and the target stays paused

#### Scenario: Tie with the user limit
- **WHEN** the user limit and the load shedding cap are both 16000 mA and lowest
- **THEN** the binding source is "user"
