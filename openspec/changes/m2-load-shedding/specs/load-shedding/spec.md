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
For a grid power reading and an EV current, the power cap SHALL be the EV current plus (power limit − grid power) divided by (effective voltage × phase count), rounded down. Exported power is negative and adds to the headroom.

#### Scenario: Single-phase headroom
- **WHEN** the charger is single-phase, the voltage 230000 mV, the power limit 9000 W, the grid power 5000 W and the EV current a steady 10000 mA
- **THEN** the power cap is 27391 mA

#### Scenario: House exporting
- **WHEN** the charger is three-phase, the voltage 230000 mV, the power limit 9000 W, the grid power −3000 W and the EV current a steady 6000 mA
- **THEN** the power cap is 23391 mA

### Requirement: The cap moves only as far as the readings prove
Nova SHALL use two EV currents for a reading, the lowest and the highest of its range. The computed cap SHALL fall to the cap given by the highest EV current when that is lower, SHALL rise to the cap given by the lowest EV current when that is higher, and SHALL otherwise stay. With no cap in force before (start, end of a fallback, MQTT settings change), it SHALL be the cap given by the lowest EV current, at once.

#### Scenario: Vehicle starts at its cap
- **WHEN** the house draws a constant 5500 W of a 9000 W limit at 230000 mV single-phase, the charge starts with a cap of 15217 mA, and a grid power reading of 8950 W arrives while the controller current readings go from 0 to 15000 mA
- **THEN** the computed cap stays 15217 mA and the charge is not paused

#### Scenario: Constant house load never pauses a charge
- **WHEN** the house load is constant and leaves room for 7000 mA or more, the effective voltage is the true one, the meter is at most 5 s late, and the vehicle starts, ramps at any speed and follows each new cap
- **THEN** shedding never pauses the charge and the cap never falls below the room left

#### Scenario: Reading taken while the vehicle slows down
- **WHEN** the power limit is 9000 W at 230000 mV single-phase, the cap in force 10000 mA, and a grid power reading of 10680 W arrives with controller current readings from 16000 down to 8000 mA in its range
- **THEN** the computed cap is 8695 mA

#### Scenario: EV ramping up before a rise
- **WHEN** a reading would allow a higher cap and the controller current readings of its range are 6000 mA then 16000 mA
- **THEN** the cap rises at most to the one computed with 6000 mA

### Requirement: The EV current of a reading is a range
The range SHALL hold the controller current readings from 10000 ms before the grid reading's receipt to 3000 ms after it, and SHALL be 0 mA when there is none. A missed or unavailable controller current reading SHALL add nothing to it. A grid reading SHALL count 3000 ms after its receipt; one over an active limit SHALL also count at once, to lower only.

#### Scenario: Controller current lost for a few seconds
- **WHEN** no controller current reading arrives for 4000 ms during a steady charge at 16000 mA and a grid power reading arrives in that gap
- **THEN** its EV current is 16000 mA and the cap does not fall because of the gap

#### Scenario: No EV current reading
- **WHEN** no controller current reading was received in the range of a grid power reading
- **THEN** the cap from that reading is computed with an EV current of 0 mA

### Requirement: The voltage only scales the power headroom
The power cap SHALL use the effective grid voltage in force in the control turn, whatever its value within 80000 to 480000 mV and whatever its source, and SHALL NOT apply the fallback because of it. A change of the voltage between two grid power readings SHALL NOT scale the EV current part of the cap. The current cap SHALL NOT depend on the voltage.

#### Scenario: Grid power at the limit
- **WHEN** the power limit and the grid power are both 9000 W, the EV current 16000 mA, and the effective voltage is 80000 mV, then 480000 mV
- **THEN** the power cap is 16000 mA with both

#### Scenario: Line-to-line voltage on a single-phase charger
- **WHEN** the true voltage is 230 V, the measured voltage 400000 mV, the power limit 9000 W, the house load a constant 5000 W, the vehicle draws a steady 32 A, and readings come 15 s apart
- **THEN** the power cap from the first reading is 23600 mA, the grid power is below 9000 W by the 5th reading, and it does not rise above 9000 W afterwards

#### Scenario: Voltage changes between two power readings
- **WHEN** the last grid power reading is 8000 W with a steady EV current of 16000 mA, the power limit is 9000 W on a single-phase charger, and the effective voltage changes from 400000 mV to 230000 mV
- **THEN** the power cap goes from 18500 mA to 20347 mA

### Requirement: The current cap counts the charger's own draw per phase
For each needed phase, Nova SHALL estimate the house current as the reading's magnitude minus the EV current, from the same range, and at least 0 mA. The current cap SHALL be the current limit minus the highest house current of the needed phases.

#### Scenario: Three-phase current limit
- **WHEN** the charger is three-phase, the current limit is 32000 mA, the EV current a steady 10000 mA, and the phase readings 22000, 30000 and 18000 mA
- **THEN** the current cap is 12000 mA

#### Scenario: Single-phase charger on the phase it uses
- **WHEN** the charger is single-phase, the current limit is 40000 mA, the L1 reading 35000 mA and the EV current a steady 16000 mA
- **THEN** the current cap is 21000 mA and the L2 and L3 readings are not used

### Requirement: The cap is recomputed from every new reading
The cap SHALL follow the live readings, so that a reduction that was too small is corrected by the next one. With a constant house load and an effective voltage equal to the true one, pausing or resuming the vehicle SHALL NOT move the computed cap by more than 1000 mA.

#### Scenario: Single-phase vehicle on a three-phase charger
- **WHEN** a three-phase charger with a single-phase vehicle charges, the house load is constant, readings come 15 s apart and the grid power exceeds the power limit by 2000 W
- **THEN** the grid power falls below the limit within 10 readings and never rises above its starting value

#### Scenario: Vehicle paused at constant house load
- **WHEN** the house load is constant, the effective voltage is the true one, and the vehicle goes from 16000 mA to paused
- **THEN** the computed cap changes by at most 1000 mA

### Requirement: Decreases apply at once
A live reading over an active limit that lowers the shedding cap SHALL lower the permitted current in the control turn that first reads it, within 1000 ms of its receipt. A reading within its limits that lowers the cap SHALL do so within 4000 ms of its receipt.

#### Scenario: Oven switched on
- **WHEN** the charger runs at a steady 32 A and a grid power reading over the power limit arrives that gives a cap of 20000 mA
- **THEN** the next control frame is `$SC 20 V`, sent within 1000 ms of the reading's receipt plus one RAPI exchange

#### Scenario: Less room without an overload
- **WHEN** the vehicle draws a steady 10 A of a 32 A cap and a grid power reading within the power limit gives a cap of 20000 mA
- **THEN** the permitted current is 20000 mA within 4000 ms of the reading's receipt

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
- **THEN** the shedding cap is 16000 mA in that turn, the gate "below minimum current" reopens, and the charge resumes at 16 A once the resume dwell and minimum off time have passed

#### Scenario: Load drops after a below-minimum pause
- **WHEN** the rise filter is 300 s, the charge was paused because the shedding cap was 4000 mA, and the computed cap becomes 12000 mA
- **THEN** the gate "below minimum current" reopens in that turn and the charge resumes at 12 A once the resume dwell and minimum off time have passed

#### Scenario: Rise after the restart
- **WHEN** the charge resumed at 12 A after a shedding stop with a rise filter of 60 s, and the computed cap then becomes 20000 mA
- **THEN** the applied cap stays at most 12000 mA until 60 s after the end of the stop

### Requirement: Missing data applies the installer's fallback
When an active limit needs an input that is not live, or shedding is enabled with no active limit, or MQTT is disabled, unconfigured or unreadable, the fallback SHALL apply: with `stop`, the shedding cap is 0 mA, so charging pauses; with `min`, the shedding cap is 6000 mA, never above the last cap applied from live readings. The fallback SHALL apply within the refresh delay plus 1000 ms of the last live reading, and within 1000 ms of an error.

#### Scenario: Meter feed stops, fallback stop
- **WHEN** the fallback is `stop`, the refresh delay 60 s, and the grid power feed stops while charging at 16 A
- **THEN** within 61000 ms of the last reading the charge is paused, the shedding cap is 0 mA and binding, and the reason says the meter data is not recent

#### Scenario: Meter feed stops, fallback min
- **WHEN** the fallback is `min` and the grid power feed stops while charging at 16 A
- **THEN** within 61000 ms of the last reading the shedding cap is 6000 mA and the charge continues at 6 A

#### Scenario: Shedding on with MQTT disabled
- **WHEN** shedding is enabled with a power limit and MQTT is disabled
- **THEN** the fallback applies and the reason says there is no meter data source

#### Scenario: Boot
- **WHEN** Nova starts with shedding enabled and fallback `stop`
- **THEN** charging stays paused by load shedding until every needed input is live

#### Scenario: Settings change during a charge
- **WHEN** the phase count or a limit changes between two control turns while every needed input is live
- **THEN** the next turn computes the cap from the kept readings with the new values, and no input loses its status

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

### Requirement: A shedding pause obeys the other pauses
A shedding pause SHALL NOT end, hide or shorten a pause held by the user, mode Off, an external stop or a firmware update. A resume command during a shedding pause SHALL be refused like behind any closed gate. The end of a shedding pause SHALL NOT resume a charge paused by the user or stopped externally.

#### Scenario: User pause during a shedding pause
- **WHEN** the user paused the charge, then the shedding fallback `stop` starts and ends
- **THEN** no `$FE` is sent until the user resumes

#### Scenario: Off then Normal during a shedding pause
- **WHEN** Nova holds a shedding pause and the user sets mode Off, then mode Normal
- **THEN** mode Normal is accepted, and one `$FE` is sent only after the shedding pause has ended and the resume dwell has passed

#### Scenario: Update during a shedding pause
- **WHEN** a Nova update restarts the unit during a shedding pause confirmed by the controller, and the readings are live again after the restart
- **THEN** the pause is Nova's own, and one `$FE` is sent after the resume dwell

### Requirement: Shedding never raises the current
With shedding enabled, whatever the grid readings, the voltage included, the permitted current SHALL be at most the one with shedding disabled. At every control turn, a retained reading SHALL never give a higher current than the same sequence of inputs with every retained reading treated as absent.

#### Scenario: Mixed live and retained inputs
- **WHEN** the charger is run on random sequences of live, retained and absent readings of every grid quantity, with any rise filter
- **THEN** at every turn the permitted current is at most the one of the same sequence with the retained readings removed

#### Scenario: Shedding enabled
- **WHEN** an installer enables shedding during a charge at 16 A and the computed cap is 32000 mA
- **THEN** the permitted current stays 16000 mA

### Requirement: Retained readings may only lower the shedding cap
For each active limit whose needed inputs all have a value and at least one of them is a retained value, Nova SHALL compute the cap with those values and the highest EV current of their range, and the shedding cap SHALL be at most that cap, in the control turn that reads it, fallback included. The rise filter and the fallback value SHALL NOT depend on a retained value. A retained value SHALL never raise the shedding cap, end a fallback or end a pause.

#### Scenario: Retained high load at boot
- **WHEN** "use retained values" is on, the fallback is `min`, the power limit 9000 W at 230000 mV single-phase, and Nova starts with only a retained grid power of 8000 W and no EV current
- **THEN** grid power is waiting, the fallback applies, and the shedding cap is 4347 mA, so the charge stays paused

#### Scenario: Retained low load at boot
- **WHEN** "use retained values" is on, the fallback is `min`, and Nova starts with only a retained grid power of 1000 W
- **THEN** grid power is waiting and the shedding cap stays 6000 mA, the fallback value

#### Scenario: Retained low load does not lift a stop
- **WHEN** the fallback `stop` holds and a retained grid power of 500 W arrives
- **THEN** the charge stays paused and the shedding cap stays 0 mA

#### Scenario: Retained stop does not reset the rise filter
- **WHEN** the rise filter is 300 s, the cap has been 10000 mA from live readings, the computed cap then becomes 20000 mA, and a retained high load pauses the charge until a live reading replaces it 60 s later
- **THEN** the shedding cap is 10000 mA after that live reading, as without the retained value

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
