# Spec Delta

## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: The cap rises only when the readings agree
The cap SHALL rise only while every needed input is live, to the lowest value computed with the lowest EV currents over the rise filter time, and at least 7 s. A fallback or an MQTT settings change SHALL NOT raise it. Two other rises exist: from the 0 mA of the fallback `stop` when the installer changes it to `min`, and the end of a pause that the overrun signal alone holds.

#### Scenario: EV ramping up before a rise
- **WHEN** a reading would allow a higher cap and the EV current went from 6000 mA to 16000 mA in the 10 s before it
- **THEN** the cap rises at most to the one computed with 6000 mA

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
