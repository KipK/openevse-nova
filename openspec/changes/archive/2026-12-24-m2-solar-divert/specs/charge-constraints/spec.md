# Spec Delta

## ADDED Requirements

### Requirement: The solar cap exists only in mode Solar
The solar cap SHALL be active in mode Solar and absent in every other mode. It SHALL be 0 mA or at least 6000 mA. Turning mode Solar on SHALL never raise the permitted current.

#### Scenario: Mode Normal
- **WHEN** the mode is Normal and the solar option is on, with any grid reading
- **THEN** the solar cap is absent and the permitted current is the same as with the option off

#### Scenario: Never above the other caps
- **WHEN** any sequence of readings, limits and faults is run in mode Solar
- **THEN** in every control turn the permitted current is at most the lowest of the other caps of that turn

## MODIFIED Requirements

### Requirement: Current caps are min-combined
The permitted current SHALL be the minimum, in mA, of every active cap: installer maximum, controller maximum, cable cap, user limit, comms-loss fallback, load shedding and solar. No source SHALL be able to override another by priority.

#### Scenario: Most restrictive cap wins
- **WHEN** the installer maximum is 32000 mA, the cable cap 20000 mA and the user limit 16000 mA
- **THEN** the permitted current is 16000 mA

#### Scenario: Optional cap absent
- **WHEN** no cable cap is reported (unplugged or PP not active) and the other caps are 32000 mA and 16000 mA
- **THEN** the permitted current is 16000 mA

#### Scenario: Load shedding below the user limit
- **WHEN** the user limit is 16000 mA and the load shedding cap is 11000 mA
- **THEN** the permitted current is 11000 mA with binding source "load shedding"

#### Scenario: Solar below the user limit
- **WHEN** the mode is Solar, the user limit is 16000 mA, the load shedding cap 20000 mA and the solar cap 9000 mA
- **THEN** the permitted current is 9000 mA with binding source "solar"

#### Scenario: Solar and load shedding tie
- **WHEN** the solar cap and the load shedding cap are both 0 mA
- **THEN** the binding source is "load shedding"

### Requirement: The load shedding cap ages towards its fallback
The load shedding cap SHALL be fresh at its value in force while every input it needs is live, and stale otherwise: 0 mA for the fallback `stop`, at most 6000 mA and never above its value in force for the fallback `min`. It SHALL be absent while shedding is disabled, and after shedding is enabled until the readings give a first value. Only solar SHALL follow it in the tie order. A load shedding cap below 6000 mA SHALL pause the charge through the gate "below minimum current", like any other cap.

#### Scenario: Load shedding stop
- **WHEN** the load shedding fallback `stop` is in force and every gate is otherwise open
- **THEN** the target is pause, the only closed gate is "below minimum current" and the binding cap is "load shedding", 0 mA

#### Scenario: Fallback min after a low cap
- **WHEN** the applied load shedding cap was 4000 mA and the fallback `min` starts
- **THEN** the load shedding cap is 4000 mA with status "stale" and the target stays paused

#### Scenario: Tie with the user limit
- **WHEN** the user limit and the load shedding cap are both 16000 mA and lowest
- **THEN** the binding source is "user"

#### Scenario: Tie with the solar cap
- **WHEN** the load shedding cap and the solar cap are both 6000 mA and lowest
- **THEN** the binding source is "load shedding"
