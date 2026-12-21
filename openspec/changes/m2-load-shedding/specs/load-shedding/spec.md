# Spec Delta

## Purpose

Caps the charging current so that the whole installation stays within the installer's power and per-phase current limits, from grid readings, with a fallback the installer chooses when the readings are missing.

## ADDED Requirements

### Requirement: A limit is active when its value and its topics are set
With shedding enabled, the power limit SHALL be active when a power limit is set and the grid power topic is configured. The current limit per phase SHALL be active when a current limit is set and at least one current topic it needs is configured: L1 for a single-phase charger, L1, L2 and L3 for a three-phase charger. The shedding cap SHALL be the minimum of the caps of the active limits.

#### Scenario: Both limits active
- **WHEN** the power limit gives a cap of 20000 mA and the current limit a cap of 14000 mA
- **THEN** the shedding cap is 14000 mA

#### Scenario: Three-phase with one current topic missing
- **WHEN** the charger is three-phase, a current limit is set, and the L1 and L2 topics are configured but not L3
- **THEN** the current limit is active, its L3 input is reported as missing, and the fallback applies

### Requirement: The effective power limit is the lower of the configured and the dynamic one
The power limit used SHALL be the configured power limit, or the dynamic power limit when it is present and lower.

#### Scenario: Dynamic limit lowers
- **WHEN** the configured power limit is 9000 W and the dynamic power limit is 6000 W
- **THEN** the power limit used is 6000 W

#### Scenario: Dynamic limit above the configured one
- **WHEN** the configured power limit is 9000 W and the dynamic power limit is 12000 W
- **THEN** the power limit used is 9000 W

### Requirement: The power cap counts the charger's own draw
On each new live grid power reading, Nova SHALL keep with it the EV current: the lowest controller current reading of the 10000 ms before that reading's receipt, and 0 mA when there is none. The power cap SHALL be that EV current plus (power limit − grid power) divided by (effective voltage × phase count), rounded down.

#### Scenario: Single-phase headroom
- **WHEN** the charger is single-phase, the voltage 230000 mV, the power limit 9000 W, the grid power 5000 W and the EV current 10000 mA
- **THEN** the power cap is 27391 mA

#### Scenario: EV ramping up after the meter reading
- **WHEN** the controller current readings of the 10000 ms before a grid power reading are 6000 mA then 16000 mA
- **THEN** the cap from that reading is computed with 6000 mA

#### Scenario: No EV current reading
- **WHEN** no controller current reading was received in the 10000 ms before a grid power reading
- **THEN** the cap from that reading is computed with an EV current of 0 mA

### Requirement: The voltage only scales the power headroom
The power cap SHALL use the effective grid voltage in force in the control turn, whatever its value within 80000 to 480000 mV and whatever its source, and SHALL NOT apply the fallback because of it. A change of the voltage between two grid power readings SHALL NOT scale the EV current part of the cap. The current cap SHALL NOT depend on the voltage.

#### Scenario: Grid power at the limit
- **WHEN** the power limit and the grid power are both 9000 W, the EV current 16000 mA, and the effective voltage is 80000 mV, then 480000 mV
- **THEN** the power cap is 16000 mA with both

#### Scenario: Line-to-line voltage on a single-phase charger
- **WHEN** the true voltage is 230 V, the measured voltage 400000 mV, the power limit 9000 W, the house load a constant 5000 W, and the vehicle draws 32 A
- **THEN** the power cap from the first reading is 23600 mA, the grid power is below 9000 W by the 5th reading, and it does not rise above 9000 W afterwards

#### Scenario: Voltage changes between two power readings
- **WHEN** the last grid power reading is 8000 W with an EV current of 16000 mA, the power limit is 9000 W on a single-phase charger, and the effective voltage changes from 400000 mV to 230000 mV
- **THEN** the power cap goes from 18500 mA to 20347 mA

### Requirement: The current cap counts the charger's own draw per phase
On each new live reading of a needed phase, Nova SHALL estimate that phase's house current as the reading's magnitude minus the EV current of the same rule, and at least 0 mA. The current cap SHALL be the current limit minus the highest house current of the needed phases.

#### Scenario: Three-phase current limit
- **WHEN** the charger is three-phase, the current limit is 32000 mA, the EV current 10000 mA, and the phase readings 22000, 30000 and 18000 mA
- **THEN** the current cap is 12000 mA

#### Scenario: Single-phase charger on the phase it uses
- **WHEN** the charger is single-phase, the current limit is 40000 mA, the L1 reading 35000 mA and the EV current 16000 mA
- **THEN** the current cap is 21000 mA and the L2 and L3 readings are not used

### Requirement: The cap is recomputed from every new reading
The cap SHALL follow each new live reading, so that a reduction that was too small is corrected by the next reading. With a constant house load and an effective voltage equal to the true one, pausing or resuming the vehicle SHALL NOT move the computed cap by more than 1000 mA.

#### Scenario: Single-phase vehicle on a three-phase charger
- **WHEN** a three-phase charger with a single-phase vehicle charges, the house load is constant and the grid power exceeds the power limit by 2000 W
- **THEN** the grid power falls below the limit within 10 readings and never rises above its starting value

#### Scenario: Vehicle paused at constant house load
- **WHEN** the house load is constant, the effective voltage is the true one, and the vehicle goes from 16000 mA to paused
- **THEN** the computed cap changes by at most 1000 mA

### Requirement: Decreases apply in the turn that reads them
A reading that lowers the shedding cap SHALL lower the permitted current in the control turn that first reads it, within 1000 ms of its receipt.

#### Scenario: Oven switched on
- **WHEN** the charger runs at 32 A and a grid power reading arrives that gives a cap of 20000 mA
- **THEN** the next control frame is `$SC 20 V`, sent within 1000 ms of the reading's receipt plus one RAPI exchange

### Requirement: Rises pass the rise filter while charging
With a rise filter of W s, the applied shedding cap SHALL never exceed any cap computed in the last W s, or since the end of the last shedding stop when that is more recent. With W = 0 the applied cap SHALL be the computed cap. The rise SHALL wait at most 1.125 × W s after the last lower value.

#### Scenario: Load drops
- **WHEN** the rise filter is 60 s, the applied cap is 10000 mA, and the computed cap becomes 20000 mA and stays there
- **THEN** the applied cap stays 10000 mA for at least 60 s and is 20000 mA within 67.5 s

#### Scenario: Filter off
- **WHEN** the rise filter is 0 s and the computed cap rises from 10000 mA to 20000 mA
- **THEN** the applied cap is 20000 mA in the same turn

### Requirement: A restart after a shedding stop never waits for the rise filter
After a shedding stop (the fallback `stop`, or a shedding cap below 6000 mA), the shedding cap SHALL be the cap computed from fresh data in the first control turn where it is at least 6000 mA and every needed input is live. The restart SHALL wait only for Nova's resume rules, never for the rise filter.

#### Scenario: Meter back after a stop
- **WHEN** the rise filter is 300 s, the fallback `stop` paused the charge, and grid power becomes live again with a computed cap of 16000 mA
- **THEN** the shedding cap is 16000 mA in that turn, the gate `load_shedding` opens, and the charge resumes at 16 A once the resume dwell and minimum off time have passed

#### Scenario: Load drops after a below-minimum pause
- **WHEN** the rise filter is 300 s, the charge was paused because the shedding cap was 4000 mA, and the computed cap becomes 12000 mA
- **THEN** the gate "below minimum current" reopens in that turn and the charge resumes at 12 A once the resume dwell and minimum off time have passed

#### Scenario: Rise after the restart
- **WHEN** the charge resumed at 12 A after a shedding stop with a rise filter of 60 s, and the computed cap then becomes 20000 mA
- **THEN** the applied cap stays at most 12000 mA until 60 s after the end of the stop

### Requirement: Missing data applies the installer's fallback
When an active limit needs an input that is not live, or shedding is enabled with no active limit, or MQTT is disabled, unconfigured or unreadable, the fallback SHALL apply: with `stop`, charging pauses; with `min`, the shedding cap is 6000 mA, never above the last applied cap. The fallback SHALL apply within the refresh delay plus 1000 ms of the last live reading, and within 1000 ms of an error.

#### Scenario: Meter feed stops, fallback stop
- **WHEN** the fallback is `stop`, the refresh delay 60 s, and the grid power feed stops while charging at 16 A
- **THEN** within 61000 ms of the last reading the charge is paused, the gate `load_shedding` is closed and the reason says the meter data is not recent

#### Scenario: Meter feed stops, fallback min
- **WHEN** the fallback is `min` and the grid power feed stops while charging at 16 A
- **THEN** within 61000 ms of the last reading the shedding cap is 6000 mA and the charge continues at 6 A

#### Scenario: Shedding on with MQTT disabled
- **WHEN** shedding is enabled with a power limit and MQTT is disabled
- **THEN** the fallback applies and the reason says there is no meter data source

#### Scenario: Boot
- **WHEN** Nova starts with shedding enabled and fallback `stop`
- **THEN** charging stays paused by load shedding until every needed input is live

### Requirement: A shedding pause resumes by Nova's resume rules
A pause caused by shedding SHALL end only when every needed input is live, the applied cap is at least 6000 mA, and Nova's resume dwell and minimum off time have passed. Shedding alone SHALL cause at most one pause and resume per 30 s, and a load crossing the limit more often than every 30 s SHALL keep the charge paused.

#### Scenario: House load oscillating around the limit
- **WHEN** the house load alternates every 5 s between a load that gives a cap of 4000 mA and one that gives 10000 mA
- **THEN** after the first pause the charge stays paused while the alternation lasts

#### Scenario: Slow oscillation
- **WHEN** the house load alternates every 40 s between a load that gives a cap of 4000 mA and one that gives 10000 mA, for 10 minutes
- **THEN** no two resumes are less than 30 s apart

#### Scenario: Low load with periodic reports
- **WHEN** the refresh delay is 60 s, the charge is paused, and the meter reports every 30 s
- **THEN** no fallback occurs over 30 minutes

### Requirement: Shedding never raises the current
With shedding enabled, whatever the grid readings, the voltage included, the permitted current SHALL be at most the one with shedding disabled. A retained reading SHALL never give a higher current than the same inputs with every retained reading treated as absent.

#### Scenario: Mixed live and retained inputs
- **WHEN** the resolver is evaluated on random mixes of live, retained and absent readings of every grid quantity
- **THEN** each result is at most the result with the retained readings removed

#### Scenario: Shedding enabled
- **WHEN** an installer enables shedding during a charge at 16 A and the computed cap is 32000 mA
- **THEN** the permitted current stays 16000 mA

### Requirement: Retained readings may only lower the shedding cap
For each active limit whose needed inputs all have a value and at least one of them is a retained value, Nova SHALL compute the cap with those values by the same rules, and the shedding cap SHALL be at most that cap, in the control turn that reads it, fallback included. A retained value SHALL never raise the shedding cap, end a fallback or end a pause.

#### Scenario: Retained high load at boot
- **WHEN** "use retained values" is on, the fallback is `min`, the power limit 9000 W at 230000 mV single-phase, and Nova starts with only a retained grid power of 8000 W and no EV current
- **THEN** grid power is waiting, the fallback applies, and the shedding cap is 4347 mA, so the charge stays paused

#### Scenario: Retained low load at boot
- **WHEN** "use retained values" is on, the fallback is `min`, and Nova starts with only a retained grid power of 1000 W
- **THEN** grid power is waiting and the shedding cap stays 6000 mA, the fallback value

#### Scenario: Retained low load does not lift a stop
- **WHEN** the fallback `stop` holds and a retained grid power of 500 W arrives
- **THEN** the charge stays paused and the gate `load_shedding` stays closed

#### Scenario: Retained power mixed with live currents
- **WHEN** a single-phase charger has a power limit of 9000 W and a current limit of 40000 mA, L1 is live at 20000 mA, grid power has only a retained 8000 W, the fallback is `min`, and the EV current is 0 mA
- **THEN** the power input is waiting, and the shedding cap is 4347 mA: the lowest of the fallback value 6000 mA, the current cap 20000 mA and the retained power cap 4347 mA

#### Scenario: Retained current after a reconnect while charging
- **WHEN** the EV draws 32000 mA, L1 is live at 36000 mA with a current limit of 40000 mA, and a reconnect replays a retained L1 of 36000 mA
- **THEN** the retained current cap is 36000 mA and the charge continues at the same current

### Requirement: Shedding state is volatile
Readings, estimates, the filter and the shedding state SHALL live in RAM only. Only an installer change of the shedding settings SHALL write to flash.

#### Scenario: One hour of shedding
- **WHEN** shedding follows readings every 2 s for one hour with the cap changing every minute
- **THEN** no record store runs and the `nvs` erase count is unchanged
