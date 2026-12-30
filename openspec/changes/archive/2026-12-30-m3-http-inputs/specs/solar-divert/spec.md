# solar-divert Delta Specification

## MODIFIED Requirements

### Requirement: Charging starts and rises only on a steady surplus
The solar cap SHALL rise, and charging SHALL start, only on a live reading, and only to the lowest current that the readings allowed over the last 60 s, and since the reading before the newest one of each needed input. A reading SHALL count until the next one of its input arrives. No setting SHALL change this time.

#### Scenario: Short sunny spell
- **WHEN** the export allows 10 A for 40 s, then nothing
- **THEN** charging does not start

#### Scenario: Steady sun
- **WHEN** the export allows 10 A steadily with a reading every 10 s
- **THEN** charging starts, at 10 A or less, between 60 s and 120 s later

#### Scenario: One low reading
- **WHEN** the export allows 12 A, except one reading that allows 8 A, while charging at 8 A
- **THEN** the cap stays at 8 A until 60 s after that reading

#### Scenario: Two slow topics
- **WHEN** grid power and battery power come every 75 s, the battery 2 s after the grid, and the export allows 10 A from one grid reading on
- **THEN** the solar cap stays at 0 mA until each input has sent two readings since

#### Scenario: Two good values after a slow low one
- **WHEN** a meter that publishes on change shows no surplus, is quiet for 75 s, then shows 4000 W of surplus twice, 6 s apart, and goes on
- **THEN** the solar cap does not rise before 60 s after the first of these values

### Requirement: Clouds hold the charge at 6 A
When a reading shows that there is not enough sun for 6 A while Nova asks for a charge, the solar cap SHALL be 6000 mA for the hold time, then 0 mA. Only an enough reading SHALL end the hold, once the newest one of each needed input came at least 60 s after the first enough grid or solar power since the last reading that was not enough, or was missing. With a hold time of 0 s the cap SHALL be 0 mA at once, except in a doubt.

#### Scenario: Cloud longer than the hold
- **WHEN** the surplus falls to 0 during a charge at 16 A with a hold of 300 s
- **THEN** the current is 6 A from the next reading, `$FS` is sent 300 s later, more or less 2 s, and not before

#### Scenario: Sun back during the hold
- **WHEN** the surplus allows 9 A again 100 s after the hold started and stays
- **THEN** the charge never stops and rises to 9 A

#### Scenario: Flicker
- **WHEN** the surplus is over 6 A for 20 s of every 60 s
- **THEN** the hold ends 300 s after it started and charging pauses

#### Scenario: One good reading of a slow meter
- **WHEN** a meter sends a value every 75 s, by turns without sun and with 4000 W of surplus, with a refresh delay of 180 s
- **THEN** charging pauses 300 s after the first reading without sun

#### Scenario: One good reading of the slower topic
- **WHEN** grid power comes every 75 s, by turns without sun and with 4000 W of surplus, and battery power reads 0 W every 10 s, or the other way round
- **THEN** charging pauses 300 s after the first reading without sun

#### Scenario: Sun for a short part of every hold
- **WHEN** each period of 300 s has 80 s of 4000 W of surplus, then no sun, with a 10 s meter
- **THEN** the charge goes on at 6 A or more, because each hold ends in time

#### Scenario: No hold
- **WHEN** the hold time is 0 s and a reading allows less than 6 A and shows power bought from the grid
- **THEN** charging pauses at that reading

### Requirement: Readings are judged once per control turn
Nova SHALL judge the latest reading of each needed input, whether MQTT or HTTP, once per control turn. A bad value that a valid one replaced before the turn is not seen: the charge then rests on a valid value. Grid power and battery power received before the same turn SHALL count as one reading, dated by the grid power, also for the end of a hold.

#### Scenario: Bad value replaced before the turn
- **WHEN** a steady surplus of 3000 W is read every 10 s, and one `unavailable` is followed by a valid value before the next control turn
- **THEN** charging starts as without the `unavailable`

#### Scenario: Both topics in one turn
- **WHEN** with car first a hold runs, a grid power that shows a purchase and, 50 ms later, a battery power that makes up for it are read in the same control turn, and the surplus stays
- **THEN** the 60 s that end the hold count from this grid power; read in two turns, they count from the next one

#### Scenario: An HTTP batch during a hold
- **WHEN** a single HTTP report supplies both grid and battery power during a solar hold
- **THEN** the turn evaluates one combined observation and the batch cannot count twice toward recovery

#### Scenario: Mixed feeds
- **WHEN** car first needs battery power over MQTT and grid power over HTTP and only the grid reports continue
- **THEN** grid updates never refresh the battery input and the normal missing-data hold and pause rules apply

### Requirement: Battery first uses the battery power when it has it
With battery first, the battery power SHALL be optional. When it is configured it SHALL be a needed input, and a discharge SHALL count as grid import. While grid power comes over HTTP, a battery power topic SHALL count as configured with MQTT disabled too.

#### Scenario: No battery power
- **WHEN** the setting is battery first and the battery power is not configured
- **THEN** Nova works from the grid power alone and reports no missing input

#### Scenario: Battery emptying into the grid
- **WHEN** the battery power is configured, the grid reads -3000 W and the battery +3300 W
- **THEN** charging does not start

#### Scenario: Battery supplying the car
- **WHEN** the battery power is configured, the vehicle draws 16000 mA and the battery reads +2500 W with the grid at 0 W
- **THEN** the solar cap is 6000 mA at this reading and the hold starts

#### Scenario: MQTT turned off with battery first
- **WHEN** the setting is battery first, grid power comes over HTTP and battery power over MQTT, the grid reads -3000 W and the battery +3300 W, and MQTT is then disabled while the grid reports continue
- **THEN** the solar cap stays at 0 mA with the reason that Nova waits for readings, and charging does not start
