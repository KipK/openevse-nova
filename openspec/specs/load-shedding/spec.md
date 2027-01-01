# load-shedding Specification

## Purpose

Caps the charging current so that the whole installation stays within the installer's power and per-phase current limits, from grid readings, with a fallback the installer chooses when the readings are missing.

## Requirements

### Requirement: A limit that is set needs its inputs
Each input uses HTTP or MQTT. With shedding enabled, a set power limit SHALL need grid power. The current limit per phase, when set, SHALL need the L1 input on a single-phase charger, and L1, L2 and L3 on a three-phase one. A needed input that is not configured SHALL be a missing input, and SHALL apply the fallback even when the other limit can be checked. A limit that is not set SHALL need nothing. The shedding cap SHALL be the minimum of the caps of the set limits.

#### Scenario: Both limits active
- **WHEN** the power limit gives a cap of 20000 mA and the current limit a cap of 14000 mA
- **THEN** the shedding cap is 14000 mA

#### Scenario: Three-phase with one current topic missing
- **WHEN** the charger is three-phase, a current limit is set, and the L1 and L2 inputs are configured but not L3
- **THEN** its L3 input is reported as missing, and the fallback applies

#### Scenario: Power limit without its topic
- **WHEN** a power limit of 9000 W and a current limit of 60000 mA are set on a single-phase charger, no grid power input is configured, and L1 is live at 20000 mA
- **THEN** the grid power input is reported as missing, and the fallback applies with the reason that an input is missing

#### Scenario: Current limit without its topics
- **WHEN** a power limit and a current limit are set, grid power is live, and no current input is configured
- **THEN** each current input the charger needs is reported as missing, and the fallback applies with the reason that an input is missing

#### Scenario: Topic of a set limit removed during a charge
- **WHEN** both limits are set, the fallback is `stop`, and the installer removes the input of one limit during a charge, then puts it back
- **THEN** the charge stays paused while the input is missing, then resumes after every needed input is live again and the resume dwell has passed

#### Scenario: Mixed phase sources
- **WHEN** three phases are required, L1 and L2 arrive via HTTP and L3 via MQTT
- **THEN** each current must independently be live before the fallback can end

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

### Requirement: The EV current of a reading is a range
Nova SHALL record at each control turn the lower of the controller current reading and the commanded current, 0 mA during a pause. A grid reading's lowest EV current SHALL cover the time from 10 s before its receipt to the next reading, and its highest from 7 s before its receipt to the next reading.

#### Scenario: Controller current reads too high
- **WHEN** the commanded current is 16000 mA, the controller current reads 17600 mA and the grid power is steadily over the power limit
- **THEN** each new reading lowers the commanded current by at least 1 A until the grid power is under the limit

### Requirement: A silent controller current never hides a load
When no controller current value was received in the last 2500 ms, Nova SHALL record 0 mA as the lowest EV current, and as the highest the lower of the last value received and the commanded current, 0 mA if none was ever received. Meanwhile a reading within its limits SHALL NOT lower the cap below the commanded current.

#### Scenario: Controller current lost for a few seconds
- **WHEN** no controller current reading arrives for 6000 ms during a steady charge at 16000 mA, and a grid power reading that leaves the cap unchanged arrives in that gap
- **THEN** the cap neither falls nor rises because of the gap

#### Scenario: Vehicle stops while the controller current is lost
- **WHEN** the vehicle draws 26000 mA, the controller reboots, no controller current value arrives for 12 s, and grid power readings without the vehicle's current arrive in that time
- **THEN** the cap does not rise above the one computed with an EV current of 0 mA

#### Scenario: Vehicle under its pilot while the controller current is lost
- **WHEN** the vehicle draws a steady 10000 mA under a commanded 32000 mA, no controller current value arrives any more, and a grid power reading 900 W over the limit arrives on a single-phase charger at 230000 mV
- **THEN** the cap is 6086 mA in the turn that reads it

### Requirement: The cap falls as far as the readings prove
While a needed input's newest live reading is over its limit, the cap SHALL be at most the one computed with that reading's highest EV current. Otherwise the cap SHALL fall to the highest value computed with the highest EV currents over the last 7 s, or at once while Nova holds the charge paused. It SHALL otherwise stay, unless the next requirement lets it rise.

#### Scenario: Vehicle starts at its cap
- **WHEN** the house draws a constant 5500 W of a 9000 W limit at 230000 mV single-phase, the charge starts with a cap of 15217 mA, and grid power readings go from 5500 to 8950 W while the controller current readings follow 3 s later
- **THEN** the cap stays 15217 mA and the charge is not paused

#### Scenario: Constant house load never pauses a charge
- **WHEN** the house load is constant and leaves room for 7000 mA or more, the effective voltage is the true one, the meter is at most 5 s late, and the vehicle starts, ramps up at any speed, follows each new cap and does not slow down by itself
- **THEN** shedding never pauses the charge and the grid power never exceeds the limit

#### Scenario: Vehicle slows down by itself then returns to full current
- **WHEN** the house load is a constant 2583 W of a 9000 W limit at 230000 mV single-phase, the controller current reads 10 % too high, the rise filter is 60 s, a report comes every 30 s, and the vehicle draws 25000 mA for longer than the rise filter, then all it is told again
- **THEN** the grid power exceeds the limit by at most the controller current error (the commanded current / 11), and is back under it, for good, within two reports

#### Scenario: Reading taken while the vehicle slows down
- **WHEN** the power limit is 9000 W at 230000 mV single-phase, the cap in force 10000 mA, and a grid power reading of 10680 W arrives with an EV current that went from 16000 down to 8000 mA in the 7 s before
- **THEN** the cap is 8695 mA in the turn that reads it

#### Scenario: One appliance during a steady charge
- **WHEN** the vehicle is steady, one appliance takes the grid over the limit and leaves room for 7000 mA or more, and the meter reports it P s later with a delay of D s
- **THEN** the grid power is under the limit within P + D + 1 s plus the time the vehicle takes to follow the pilot

### Requirement: The cap rises only when the readings agree
The cap SHALL rise only while every needed input is live, to the lowest value computed with the lowest EV currents over the rise filter time, and at least 7 s. A fallback or an MQTT settings change SHALL NOT raise it. Two other rises exist: from the 0 mA of the fallback `stop` when the installer changes it to `min`, and the end of a pause that the overrun signal alone holds.

#### Scenario: EV ramping up before a rise
- **WHEN** a reading would allow a higher cap and the EV current went from 6000 mA to 16000 mA in the 10 s before it
- **THEN** the cap rises at most to the one computed with 6000 mA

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
- **THEN** the cap that the reading allows goes from 18500 mA to 20347 mA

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
A live reading over a set limit that lowers the shedding cap SHALL lower the permitted current in the control turn that first reads it, within 1000 ms of its receipt. A reading within its limits that lowers the cap SHALL do so within 9000 ms.

#### Scenario: Oven switched on
- **WHEN** the charger runs at a steady 32 A and a grid power reading over the power limit arrives that gives a cap of 20000 mA
- **THEN** the next control frame is `$SC 20 V`, sent within 1000 ms of the reading's receipt plus one RAPI exchange

#### Scenario: Less room without an overload
- **WHEN** the vehicle draws a steady 10 A of a 32 A cap and the grid power readings, all within the power limit, now give a cap of 20000 mA
- **THEN** the permitted current is 20000 mA within 9000 ms of the first of them

#### Scenario: Dynamic limit lowered under the present load
- **WHEN** the grid power is a steady 8000 W under a 9000 W limit and the dynamic power limit becomes 6000 W
- **THEN** the permitted current falls in the control turn that reads the new limit

### Requirement: Rises pass the rise filter while charging
With a rise filter of W s, a rise SHALL never take the shedding cap above any value the readings allowed in the last W s, or since the end of the last shedding stop when that is more recent. With W under 7 s, 7 s SHALL apply. A rise SHALL happen only in a control turn that takes a live reading of a needed input, at the latest the first one 1.125 × W s after the last lower value, and never above what the previous reading of any needed input allows.

#### Scenario: Load drops
- **WHEN** the rise filter is 60 s, the applied cap is 10000 mA, readings come every 10 s, and the computed cap becomes 20000 mA and stays there
- **THEN** the applied cap stays 10000 mA for at least 60 s and is 20000 mA within 78 s

#### Scenario: Filter off
- **WHEN** the rise filter is 0 s, the vehicle is steady, readings come every second and the computed cap rises from 10000 mA to 20000 mA
- **THEN** the applied cap is 20000 mA after 7 s at the earliest and 10 s at the latest

#### Scenario: One low reading between two high ones
- **WHEN** the rise filter is 0 s, readings come every 30 s, and one grid power reading allows 20000 mA while those before and after it allow 10000 mA
- **THEN** the applied cap stays 10000 mA

#### Scenario: Two inputs out of step
- **WHEN** the power and current limits are both set, one L1 reading allows more than the ones before it, and only grid power readings follow
- **THEN** the applied cap does not rise until another L1 reading allows it

#### Scenario: Dynamic limit raised while charging
- **WHEN** the dynamic power limit goes from 6000 W to 8300 W during a charge at 10000 mA and no grid power reading follows
- **THEN** the applied cap stays 10000 mA, and rises with the next grid power reading that comes after the rise filter time

### Requirement: A restart after a shedding stop never waits for the rise filter
After a shedding stop (the fallback `stop`, or a cap below 6000 mA from the readings), the cap SHALL be the one computed from fresh data in the first control turn where it is at least 6000 mA and every needed input is live. After a pause under the overrun signal it SHALL be at most 6000 mA, once the signal is off and any wait is over. In all other cases only the resume rules SHALL delay the restart. While the sun decides, the solar cap SHALL also ask for its 60 s of steady surplus.

#### Scenario: Meter back after a stop
- **WHEN** the rise filter is 300 s, the fallback `stop` paused the charge, and grid power becomes live again with a computed cap of 16000 mA
- **THEN** the shedding cap is 16000 mA in that turn, the gate "below minimum current" reopens, and the charge resumes at 16 A once the resume dwell and minimum off time have passed

#### Scenario: Load drops after a below-minimum pause
- **WHEN** the rise filter is 300 s, the charge was paused because the shedding cap was 4000 mA, and the computed cap becomes 12000 mA
- **THEN** the gate "below minimum current" reopens in that turn and the charge resumes at 12 A once the resume dwell and minimum off time have passed

#### Scenario: Rise after the restart
- **WHEN** the charge resumed at 12 A after a shedding stop with a rise filter of 60 s, and the computed cap then becomes 20000 mA
- **THEN** the applied cap stays at most 12000 mA until 60 s after the end of the stop

#### Scenario: Meter back after a stop in mode Solar
- **WHEN** the mode is Solar with a steady surplus of 10 A, the rise filter is 300 s, and the grid power becomes live again after the fallback `stop` paused the charge
- **THEN** the shedding cap is back in that turn, and the charge resumes at 10 A after 60 s of steady surplus and the resume dwell, not after 300 s

### Requirement: Missing data applies the installer's fallback
When shedding settings are unreadable or a required input is missing or not live, including an input relying on disabled, unconfigured or unreadable MQTT, the fallback SHALL apply: with `stop`, the shedding cap is 0 mA, so charging pauses; with `min`, the shedding cap is 6000 mA, or the cap in force when that is lower. The fallback SHALL apply within the refresh delay plus 1000 ms of the last live reading, and within 1000 ms of an error.

#### Scenario: Meter feed stops, fallback stop
- **WHEN** the fallback is `stop`, the refresh delay 60 s, and the grid power feed stops while charging at 16 A
- **THEN** within 61000 ms of the last reading the charge is paused, the shedding cap is 0 mA and binding, and the reason says the meter data is not recent

#### Scenario: Meter feed stops, fallback min
- **WHEN** the fallback is `min` and the grid power feed stops while charging at 16 A
- **THEN** within 61000 ms of the last reading the shedding cap is 6000 mA and the charge continues at 6 A

#### Scenario: Shedding on with MQTT disabled
- **WHEN** shedding is enabled with only a power limit, no HTTP grid power source and MQTT disabled
- **THEN** the fallback applies and the reason says there is no meter data source

#### Scenario: Boot
- **WHEN** Nova starts with shedding enabled and fallback `stop`
- **THEN** charging stays paused by load shedding until every needed input is live

#### Scenario: Settings change during a charge
- **WHEN** the phase count or a limit changes between two control turns while every needed input is live
- **THEN** the next turn computes the cap from the kept readings with the new values, and no input loses its status

#### Scenario: HTTP alone
- **WHEN** MQTT is off and each input needed by the set limits is live over HTTP
- **THEN** shedding computes its usual caps and MQTT being off causes no fallback

#### Scenario: One required input still available
- **WHEN** MQTT is off, both limits are set on a single-phase unit, L1 is live over HTTP and grid power has no source
- **THEN** fallback reports `input_missing` for grid power and L1 stays live

#### Scenario: One required phase stops
- **WHEN** HTTP L3 stops, the refresh delay is 60 s and the other phases continue over MQTT
- **THEN** shedding applies the fallback within 61000 ms of the last live L3 reading and only recovers under the usual recovery and dwell rules

### Requirement: A fallback only lowers the cap
During a fallback the shedding cap SHALL NOT rise, unless the installer changes `stop` to `min` or a pause by the overrun signal ends, and live readings of an input that is still waiting SHALL still lower it. An MQTT settings change SHALL NOT raise the cap in force.

#### Scenario: First live reading as high as the retained one
- **WHEN** the fallback is `min`, a retained grid power of 8000 W holds a pause at 4347 mA, and the first live reading is also 8000 W
- **THEN** the shedding cap stays 4347 mA in every turn, and a resume command is refused

#### Scenario: Fallback stop changed to min with a dead meter
- **WHEN** the fallback `stop` holds, no reading arrives, and the installer stores the fallback `min`
- **THEN** the shedding cap goes from 0 to 6000 mA, or to the cap in force before the stop when that was lower

#### Scenario: MQTT settings saved during a low cap
- **WHEN** the shedding cap is 3000 mA, the fallback is `min` and the installer stores new MQTT settings
- **THEN** the shedding cap stays 3000 mA until every needed input is live

### Requirement: A shedding pause resumes by Nova's resume rules
A pause caused by shedding SHALL end only when every needed input is live, the applied cap is at least 6000 mA, and Nova's resume dwell and minimum off time have passed. With the fallback `min`, the inputs need not be live after a Nova restart, or after a pause by the overrun signal and the rise filter time: the fallback cap applies. Shedding alone SHALL cause at most one pause and resume per 30 s, and a load crossing the limit more often than every 30 s SHALL keep the charge paused.

#### Scenario: House load oscillating around the limit
- **WHEN** the house load alternates every 5 s between a load that gives a cap of 4000 mA and one that gives 10000 mA
- **THEN** after the first pause the charge stays paused while the alternation lasts

#### Scenario: Slow oscillation
- **WHEN** the house load alternates every 40 s between a load that gives a cap of 4000 mA and one that gives 10000 mA, for 10 minutes
- **THEN** no two resumes are less than 30 s apart

#### Scenario: Low load with periodic reports
- **WHEN** the refresh delay is 90 s, the default, the charge is paused, and the meter reports every 30 s
- **THEN** no fallback occurs over 30 minutes

#### Scenario: Restart with fallback min and no reading
- **WHEN** the fallback is `min`, Nova restarts during a shedding pause that it hands over to its next run, and no live or retained reading arrives
- **THEN** the shedding cap is 6000 mA, one `$FE` is sent no earlier than 30000 ms after Nova's start, and the charge stays at 6000 mA at most until every needed input is live

#### Scenario: Restart with fallback stop and no reading
- **WHEN** the fallback is `stop`, Nova restarts during a shedding pause that it hands over to its next run, and no reading arrives
- **THEN** the status is "paused by Nova" and no `$FE` is sent

### Requirement: A shedding pause obeys the other pauses
A shedding pause SHALL NOT end, hide or shorten a pause held by the user, mode Off or a firmware update. A resume command during a shedding pause SHALL be refused like behind any closed gate, unless it gives the start of `manual-start`: it is then accepted and the charge deferred. The end of a shedding pause SHALL NOT resume a charge paused by the user.

#### Scenario: User pause during a shedding pause
- **WHEN** the user paused the charge, then the shedding fallback `stop` starts and ends
- **THEN** no `$FE` is sent until the user resumes

#### Scenario: Off then Normal during a shedding pause
- **WHEN** Nova holds a shedding pause and the user sets mode Off, then mode Normal
- **THEN** mode Normal is accepted, and one `$FE` is sent only after the shedding pause has ended and the resume dwell has passed

#### Scenario: Update during a shedding pause
- **WHEN** a Nova update restarts the unit during a shedding pause confirmed by the controller, and the readings are live again after the restart
- **THEN** the pause is Nova's own, and one `$FE` is sent after the resume dwell

#### Scenario: Start during a shedding pause
- **WHEN** a car waits by `manual-start` while the shedding cap is below 6000 mA, and a resume command arrives
- **THEN** it is accepted, no `$FE` is sent during the shedding pause, and one is sent once the pause has ended and the resume dwell has passed

#### Scenario: Resume of a started charge during a shedding pause
- **WHEN** the start was already given and a resume command arrives during the shedding pause
- **THEN** it is refused with the closed gate "permitted current below 6000 mA", and the start stays

### Requirement: Nothing resumes a charge during a shedding pause
While the shedding cap is below 6000 mA, Nova SHALL send neither `$FE` nor an `$SB` that ends the pause for any command, button press, mode change or controller reboot. An installer's console command keeps its own rules.

#### Scenario: Commands during a shedding pause
- **WHEN** random commands, button presses, mode changes and controller reboots arrive while the shedding cap is below 6000 mA
- **THEN** no `$FE` and no `$SB` that ends the pause is sent until the cap is 6000 mA or more

### Requirement: Shedding never raises the current
With shedding enabled, whatever the grid readings, the voltage included, the permitted current SHALL be at most the one with shedding disabled.

#### Scenario: Shedding enabled
- **WHEN** an installer enables shedding during a charge at 16 A and the computed cap is 32000 mA
- **THEN** the permitted current stays 16000 mA

### Requirement: The same run without retained readings is never lower
At every control turn, for the same live readings, controller current readings, commanded currents, voltage and settings, the shedding cap with retained readings SHALL be at most the cap with every retained reading treated as absent. A retained reading SHALL never enter the cap in force, the rise filter or an input's status. A pause it causes can change what follows: a later shedding stop then ends as any other, at the cap that live readings alone allow.

#### Scenario: Mixed live and retained inputs
- **WHEN** load shedding is run on random sequences of live, retained and absent readings of every grid quantity, with any rise filter
- **THEN** at every turn the shedding cap is at most the one of the same sequence, with the same commanded and controller currents, without the retained readings

### Requirement: Retained readings may only lower the shedding cap
Each needed input with a retained value SHALL give its own cap, computed with that value and the highest EV current of the 7 s before its receipt, and the shedding cap SHALL be at most that cap, in the control turn that reads it, fallback included. The cap from live readings, the rise filter and the fallback value SHALL NOT depend on a retained value. A retained value SHALL never raise the shedding cap, end a fallback or end a pause.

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

### Requirement: The overrun signal is an optional input
Load shedding SHALL take an optional on/off signal that says that the supply limit is exceeded, over MQTT or HTTP, from any source. It SHALL NOT be a needed input nor replace one: a limit and its inputs stay required. No source, silence, an error or an off signal SHALL apply no fallback, and while it has not been on, every cap SHALL be the one without this input.

#### Scenario: Signal never received
- **WHEN** a signal source is configured, nothing arrives from it, and grid power is live under the power limit
- **THEN** the state is active, no fallback applies, and the shedding cap is the one of the same run without a signal source

#### Scenario: Signal without a meter
- **WHEN** a signal source and a power limit are set, no grid power source is configured, and the fallback is `min`
- **THEN** the reason is `no_source` until the signal pauses the charge, the shedding cap is 6000 mA at most, and the signal can still pause the charge

#### Scenario: Load shedding off
- **WHEN** load shedding is disabled and the signal is on
- **THEN** no cap changes, and the overrun delay starts only when load shedding is enabled

### Requirement: Without a reading over the limit the signal lowers to 6 A
While the signal is on, the shedding cap SHALL be at most 6000 mA once the overrun delay has passed. The delay SHALL count from the receipt of the signal, or from enabling load shedding if that is later. The first live reading over a set limit received before its end SHALL start it again, once: that reading lowers the cap at once, as without the signal. A reading within its limits, or a later one over them, SHALL NOT restart it. The cap SHALL follow within 1000 ms.

#### Scenario: Meter behind the signal
- **WHEN** the overrun delay is 15 s, the car charges at 32 A, the signal comes on and no reading arrives
- **THEN** the shedding cap is 6000 mA between 15000 and 16000 ms after the signal, and `$SC 6 V` is sent

#### Scenario: Reading over the limit before the delay
- **WHEN** the overrun delay is 15 s, the signal comes on, 12 s later a live grid power reading over the limit gives a cap of 14000 mA, and the signal goes off 12 s after that reading
- **THEN** the shedding cap is 14000 mA in the turn that reads it, and the signal never lowers it to 6000 mA

#### Scenario: Readings over the limit again and again
- **WHEN** the overrun delay is 15 s, the charger is single-phase at 230000 mV, the car charges at 32 A, the signal stays on, and a live grid power reading 100 W over the limit arrives 5 s after it came on and every 5 s after that
- **THEN** each reading lowers the cap by 1000 mA at most, the cap is above 6000 mA in the last turn before 20 s, and at most 6000 mA within 1000 ms after 20 s

#### Scenario: First reading barely over the limit
- **WHEN** the overrun delay is 15 s, the car charges at 32 A, the signal stays on, one live reading 100 W over the limit arrives 14 s after it came on, and no other
- **THEN** the shedding cap is above 6000 mA until 29 s after the signal came on, and at most 6000 mA within 1000 ms after that

#### Scenario: Reading measured before the overrun
- **WHEN** the overrun delay is 15 s, the signal comes on, and 3 s later a live reading within the limit arrives, measured before the overrun
- **THEN** the shedding cap is still 6000 mA 15 s after the signal came on

### Requirement: At 6 A the signal pauses only without live readings
Once the signal has stayed on for the overrun delay again after the end of the first one, it SHALL hold the shedding cap at 0 mA, within 1000 ms, from the first turn in which a needed input is not live until it goes off. While every needed input is live, the signal alone SHALL keep the cap at 6000 mA and SHALL NOT pause, whenever their last reading arrived. Readings SHALL go on lowering the cap as without the signal: one over the limit at 6 A pauses the charge.

#### Scenario: Stuck signal with good readings
- **WHEN** the overrun delay is 15 s, the signal stays on for one hour, and grid power readings within the limit arrive every 5 s
- **THEN** the shedding cap is 6000 mA after 15 s and stays so for the hour, and the relay does not open

#### Scenario: Slow meter at any phase
- **WHEN** the overrun delay is 15 s and the refresh delay 90 s, the power limit is 9000 W, single-phase at 230000 mV, readings were live before the signal, the house goes to 3000 W as the signal comes on and the car draws 32 A and slows down within 3 s; the signal stays on, and the meter sends every 30 s with a lag of 4 s, first 1, 8, 16, 24 or 29 s after the signal
- **THEN** in each of the five cases the charge is at 6 A two minutes after the signal, and was never paused

#### Scenario: Slow meter at any phase, overrun that goes on
- **WHEN** as above, but the house goes to 9500 W as the signal comes on
- **THEN** in each of the five cases the charge is paused in the turn that takes the first reading measured after the signal came on, and stays paused while the signal is on

#### Scenario: No live reading at all
- **WHEN** the overrun delay is 15 s, the fallback is `min`, no needed input is live, and the signal comes on and stays on
- **THEN** the shedding cap is at most 6000 mA for 30 s, then 0 mA within 1000 ms

#### Scenario: Meter silent after a reading measured before the overrun
- **WHEN** the refresh delay is 90 s, the fallback is `min`, the signal comes on and stays on, a reading within the limit arrives 3 s later, measured before the overrun, and none after it
- **THEN** the shedding cap is 6000 mA 15 s after the signal, and 0 mA within 1000 ms of the input becoming stale, 93 s after the signal

#### Scenario: Meter lost, then back, during the pause
- **WHEN** the signal holds a pause because the input was stale, and readings within the limit are live again while the signal is on
- **THEN** the shedding cap stays 0 mA until the signal goes off and the rise filter time has passed

#### Scenario: Old reading received after the fall to 6 A
- **WHEN** the overrun delay is 15 s, the rise filter 60 s, the power limit 9000 W, single-phase at 230000 mV, the house takes 3000 W, the signal lowers the car from 32 A to 6 A at 15 s, a live reading of 10360 W measured at 32 A arrives at 27 s, readings of 3000 W follow every 5 s, and the signal goes off at 40 s
- **THEN** the shedding cap is 86 mA in the turn that takes the reading of 27 s and the charge pauses; the cap is 6000 mA in the turn that sees the signal off, one `$FE` is sent once the resume dwell has passed, and the cap is above 6000 mA at 100 s at the earliest

### Requirement: The shedding cap never rises while the signal is on
While the signal is on, and from the turn that first sees it, no reading, no fallback or end of one, and no change of a limit, of the fallback or of the rise filter SHALL raise the shedding cap. A store of the MQTT or measurement settings ends the signal, and the rules of its end SHALL then apply.

#### Scenario: Room shown while the signal is on
- **WHEN** the cap in force is 10000 mA, the rise filter 0 s, the signal is on and live readings allow 20000 mA for 5 s
- **THEN** the shedding cap stays 10000 mA

#### Scenario: Room and signal in the same turn
- **WHEN** the cap in force is 10000 mA and one control turn sees both the signal come on and a live reading that would raise the cap to 20000 mA
- **THEN** the shedding cap stays 10000 mA

#### Scenario: Meter back while the signal is on
- **WHEN** the fallback `stop` holds a pause, the signal is on, and grid power becomes live again with room for 16 A
- **THEN** the shedding cap stays 0 mA until the signal goes off

#### Scenario: Measurements stored during a pause by the signal
- **WHEN** the signal holds a pause, the fallback is `min` and the installer stores the measurement settings
- **THEN** the signal is off, the readings are missing, and the shedding cap goes from 0 to 6000 mA at the end of the rise filter time, not before

### Requirement: After the signal the usual rules apply
When the signal goes off, the shedding cap SHALL be the cap in force. If the signal had paused the charge, it SHALL first stay 0 mA for the rise filter time, at least 7 s, with or without live readings. The cap SHALL then be at most 6000 mA if the signal had lowered it, or was on during a stop by the readings or a fallback. From there it SHALL rise by the rise filter, counted from the last of these ends. The resume dwell and minimum off time SHALL still apply.

#### Scenario: Signal goes off after a pause
- **WHEN** the signal paused the charge, readings with room for 32 A have been live again since before it goes off, and the rise filter is 60 s
- **THEN** the shedding cap stays 0 mA for 60 s, then is 6000 mA, one `$FE` is sent 90 s after the signal went off, at the end of the resume dwell, and the cap is above 6000 mA at the earliest 120 s after the signal went off

#### Scenario: Signal back during the wait
- **WHEN** the signal paused the charge, goes off, and comes on again 40 s later for 20 s, with an overrun delay of 15 s and a rise filter of 60 s, and no reading arrives
- **THEN** the shedding cap stays 0 mA until 60 s after the second time it went off, because it was on for the overrun delay without live readings

#### Scenario: One meter gap, then a signal that repeats
- **WHEN** one gap of the meter lets the signal pause the charge, the meter is then live again within the limit, the signal goes off, and it repeats 40 s off and 20 s on, with an overrun delay of 15 s and a rise filter of 60 s
- **THEN** the shedding cap is 6000 mA in the turn that sees the signal off 60 s after the end of the pause, one `$FE` is sent at the end of the resume dwell, and the charge goes on at 6 A at most

#### Scenario: Short signals during the wait
- **WHEN** the signal paused the charge, goes off, and then comes on for 5 s and goes off for 5 s, again and again, with an overrun delay of 15 s and a rise filter of 60 s
- **THEN** the shedding cap is 6000 mA the first time the signal is off 60 s or more after the end of the pause, and not above it while this lasts

#### Scenario: Signal goes off with the meter lost
- **WHEN** the fallback is `min`, the rise filter 60 s, no reading arrives, and the signal that paused the charge goes off
- **THEN** the shedding cap stays 0 mA for 60 s, then is 6000 mA, and one `$FE` is sent at the end of the resume dwell that follows

#### Scenario: Meter back from the fallback stop before the signal ends
- **WHEN** the fallback `stop` holds a pause, grid power becomes live with room for 16 A while the signal is on and before twice the overrun delay, then the signal goes off with a rise filter of 60 s
- **THEN** the shedding cap is at most 6000 mA in that turn, and rises above it at the earliest 60 s later

#### Scenario: Stop by the readings, signal that had not acted
- **WHEN** the overrun delay is 15 s, the rise filter 60 s, live readings put the cap at 4000 mA 3 s after the signal came on, show room for 10000 mA from 8 s on, and the signal goes off at 12 s
- **THEN** the shedding cap is 4000 mA while the signal is on, 6000 mA in the turn that sees it off, and above 6000 mA at 72 s at the earliest

#### Scenario: Stop by the readings, signal that had acted
- **WHEN** the overrun delay is 15 s, the rise filter 60 s, the signal lowered the cap to 6000 mA at 15 s, live readings put it at 4000 mA at 25 s, show room for 10000 mA from 30 s on, and the signal goes off at 40 s
- **THEN** the shedding cap is 4000 mA until 40 s, 6000 mA in the turn that sees the signal off, and above 6000 mA at 100 s at the earliest

#### Scenario: Signal that trips below Nova's limit
- **WHEN** the signal comes on above 6000 W and goes off below it, the power limit is 12000 W, the house takes 2000 W, the car 7400 W at 32 A, and readings are live
- **THEN** the charge goes to 6 A after each overrun delay and back up at the earliest one rise filter time after the signal goes off, again and again, and the relay never opens

#### Scenario: Signal that returns at each resume without readings
- **WHEN** the fallback is `min`, no reading arrives, the overrun delay is 15 s, the rise filter 60 s, and the signal comes on each time the car draws 6 A and goes off 7 s after it stops
- **THEN** `$FE` is sent at least 90 s after the signal went off, and the relay closes at most 29 times an hour

#### Scenario: Signal that 6 A does not end, with live readings
- **WHEN** the signal comes on above 6000 W and goes off below it, the power limit is 12000 W, the house alone takes 5500 W, and readings are live
- **THEN** the charge stays at 6 A while the signal is on, and the relay never opens

#### Scenario: Signal that flickers
- **WHEN** the overrun delay is 15 s and the signal goes on for 5 s and off for 5 s, again and again
- **THEN** the signal neither lowers the cap to 6 A nor pauses the charge, and the cap does not rise meanwhile

#### Scenario: Pause held by something else
- **WHEN** the user pauses the charge while the signal holds it, then the signal goes off
- **THEN** no `$FE` is sent until the user resumes

### Requirement: A pause under the signal restarts at 6 A
A pause is under the signal if the signal was on during it, or if it began within the rise filter time after a signal that had lowered the cap. From its end the shedding cap SHALL stay at most 6000 mA for the rise filter time, and at least 40 s, so that `$FE` is sent at 6 A whatever the filter. A pause that begins during that time SHALL restart at 6000 mA at most, and SHALL NOT make that time longer.

#### Scenario: Old reading received just after the signal
- **WHEN** the overrun delay is 15 s, the rise filter 60 s, the power limit 9000 W, single-phase at 230000 mV, the house takes 1700 W, the signal lowers the car from 32 A to 6 A at 15 s and goes off at 25 s or at 27 s, a live reading of 9060 W measured at 32 A arrives at 26 s, and readings of 1700 W follow from 30 s on
- **THEN** the charge pauses at 26 s, the shedding cap is 6000 mA at 30 s, `$FE` is sent with 6 A in force once the resume dwell has passed, and the cap is above 6000 mA at 90 s at the earliest

#### Scenario: Restart with a short rise filter
- **WHEN** the rise filter is 0, 10 or 30 s, the signal or a reading received while it is on paused the charge, the signal goes off, and readings show room for 32 A
- **THEN** `$FE` is sent with 6 A in force, and the cap rises above 6000 mA only after it, 40 s after the end of the pause at the earliest

#### Scenario: Short rise filter and a new stop during the 6 A time
- **WHEN** the rise filter is 0 s, a pause under the signal ends at 0 s, a reading over the limit stops the charge again at 3 s, and readings show room from 23 s on
- **THEN** the cap is at most 6000 mA until 40 s, and `$FE` may be sent above 6 A after that, as without the signal

#### Scenario: Stops again and again after one signal
- **WHEN** the rise filter is 60 s, the signal is on once for 20 s and lowers the cap, and then the house is over the power limit for 10 s every 50 s for 3 hours
- **THEN** the shedding cap is at 6000 mA for 2 minutes at most in these 3 hours, and every restart after these 2 minutes is at the computed cap
