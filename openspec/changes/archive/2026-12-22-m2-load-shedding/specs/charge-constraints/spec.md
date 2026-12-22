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

## ADDED Requirements

### Requirement: The load shedding cap ages towards its fallback
The load shedding cap SHALL be fresh at its value in force while every input it needs is live, and stale otherwise: 0 mA for the fallback `stop`, at most 6000 mA and never above its value in force for the fallback `min`. It SHALL be absent while shedding is disabled, and after shedding is enabled until the readings give a first value. It SHALL be last in the tie order. A load shedding cap below 6000 mA SHALL pause the charge through the gate "below minimum current", like any other cap.

#### Scenario: Load shedding stop
- **WHEN** the load shedding fallback `stop` is in force and every gate is otherwise open
- **THEN** the target is pause, the only closed gate is "below minimum current" and the binding cap is "load shedding", 0 mA

#### Scenario: Fallback min after a low cap
- **WHEN** the applied load shedding cap was 4000 mA and the fallback `min` starts
- **THEN** the load shedding cap is 4000 mA with status "stale" and the target stays paused

#### Scenario: Tie with the user limit
- **WHEN** the user limit and the load shedding cap are both 16000 mA and lowest
- **THEN** the binding source is "user"
