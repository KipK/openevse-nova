# solar-divert Specification

## Purpose

Charges the car with the power that a home with solar panels would otherwise send to the grid: usable surplus, start, 6 A hold, pause, home battery priority, and the reason shown for each.

## Requirements

### Requirement: One setting chooses the reference
A setting SHALL choose the reference of solar charging: grid surplus (default) or solar power for the car. Only the inputs of the chosen reference SHALL be needed; a reading of the other SHALL never start a computation nor refresh anything. A change of the reference or of the battery setting SHALL drop everything proven before it and apply the new one as if mode Solar had just been chosen; so SHALL a change of the accepted grid power or of the phase count. A hold that runs SHALL keep its start.

#### Scenario: Both topics received
- **WHEN** the reference is grid surplus and the solar power for the car arrives every second beside a grid power every 30 s
- **THEN** the solar cap moves at most once per grid power reading, and the same as without the other topic

#### Scenario: Grid feed stops, the other goes on
- **WHEN** the reference is grid surplus, no charge runs and only the grid power is stale
- **THEN** the solar cap is 0 mA with the reason that the reading is too old

#### Scenario: Reference changed during a charge
- **WHEN** a charge follows 5000 W of solar power for the car and the installer chooses grid surplus while the grid imports 3000 W
- **THEN** the current falls to what the grid reading allows in the next control turn, and does not rise for 60 s

#### Scenario: Settings saved again during a hold
- **WHEN** the hold of 300 s started 200 s ago and the installer changes the battery setting, still without enough sun
- **THEN** charging pauses 100 s later, not 300 s

#### Scenario: Accepted grid power lowered
- **WHEN** a charge goes on at 6 A thanks to 700 W of accepted grid power and the installer stores 0 W
- **THEN** the hold starts at the latest with the next reading

### Requirement: Solar power for the car is taken as it is
With the reference solar power for the car, the target SHALL be the received power divided by the voltage and the installer phase count. Nova SHALL make no assumption on its origin (panel production, or a value computed by a home automation): it SHALL NOT subtract the house, the battery or the car, nor need the grid power. A negative value SHALL count as 0 W.

#### Scenario: Steady power
- **WHEN** the solar power for the car is 3000 W steadily at 230 V on one phase, with no accepted grid power
- **THEN** charging starts at 13 A

#### Scenario: Less power
- **WHEN** the vehicle draws 5000 mA of a cap of 13000 mA and a reading shows 2000 W
- **THEN** the solar cap is 8000 mA in the same control turn

#### Scenario: Nothing for the car
- **WHEN** the value reads -900 W during a charge, because the house uses more than the sun gives
- **THEN** it counts as 0 W, the hold starts, and charging pauses after it

#### Scenario: Value above what the meters show
- **WHEN** a home automation publishes 4000 W while the grid power reads 0 W and the vehicle does not charge
- **THEN** charging starts at 17 A

### Requirement: Both references share the same rules in time
Start and rise after 60 s, fall at the next reading, accepted grid power, hold, missing data, whole amperes and the pause rules SHALL be the same with both references.

#### Scenario: Home automation stops
- **WHEN** the solar power for the car has not been received for longer than the refresh delay during a charge
- **THEN** the current falls to 6 A with the reason that the reading is too old, and charging pauses after the hold time

#### Scenario: Short peak
- **WHEN** the solar power for the car is 3000 W for 40 s, then 500 W
- **THEN** charging does not start

### Requirement: The battery setting belongs to the grid surplus
With the reference solar power for the car, the battery setting SHALL have no effect and the battery power SHALL NOT be needed. The stored choice SHALL be kept for a return to the grid surplus.

#### Scenario: Battery first stored
- **WHEN** battery first is stored, the reference is solar power for the car at 3000 W and the accepted grid power 200 W
- **THEN** charging starts at 13 A, and battery first applies again once the reference is grid surplus

### Requirement: Accepted grid power only fills the gap to 6 A
With either reference, the accepted grid power SHALL count only for the 6 A minimum: when the sun alone allows less than 6000 mA, the target SHALL be 6000 mA if the sun and the accepted power together reach it. Above 6000 mA the target SHALL be what the sun alone allows. Battery first SHALL NOT use it.

#### Scenario: Gap filled
- **WHEN** the accepted grid power is 700 W, the vehicle does not charge and the grid reads -900 W steadily at 230 V
- **THEN** charging starts at 6 A

#### Scenario: More sun than the minimum
- **WHEN** the accepted grid power is 700 W and the sun alone allows 9 A steadily
- **THEN** the solar cap is 9000 mA, not 12000 mA

#### Scenario: Import above 6 A
- **WHEN** the accepted grid power is 700 W, the vehicle draws 10000 mA at 230 V and the grid reads 500 W of import
- **THEN** the solar cap falls to 7000 mA at this reading

#### Scenario: Import accepted at 6 A
- **WHEN** the accepted grid power is 700 W, the vehicle draws 6000 mA and the grid reads 500 W of import for one hour
- **THEN** charging goes on at 6 A, with no hold

#### Scenario: Solar power for the car
- **WHEN** the reference is solar power for the car, with 1000 W steadily and 500 W accepted
- **THEN** charging starts at 6 A

#### Scenario: Not enough together
- **WHEN** the accepted grid power is 300 W and the sun alone allows 900 W of the 1380 W that 6 A needs
- **THEN** charging does not start

### Requirement: The usable surplus comes from the grid meter
With the reference grid surplus, Nova SHALL compute the current that brings the grid power to its aim: the vehicle's measured current at the time of the reading, plus the difference between the aim and the grid power, divided by the voltage and the installer phase count. The aim SHALL be 0 W, import being positive, except with battery first.

#### Scenario: Surplus while charging
- **WHEN** the vehicle draws 8000 mA on one phase at 230 V and the grid reads -690 W steadily, with no accepted grid power
- **THEN** the solar cap rises to 11000 mA

#### Scenario: Surplus too small on three phases
- **WHEN** the phase count is 3, the grid reads -3000 W and the vehicle does not charge
- **THEN** charging does not start, because 6 A on three phases needs about 4100 W

### Requirement: Car first counts what the battery takes
With the setting car first, Nova SHALL add the battery power (positive while discharging) to the grid power before comparing it with the aim, so that power going into the battery counts as surplus and power coming out of it does not. The battery power SHALL be a needed input.

#### Scenario: Battery taking the surplus
- **WHEN** the setting is car first, the vehicle does not charge, the grid reads 0 W and the battery -2500 W steadily
- **THEN** charging starts at 10 A

#### Scenario: Battery supplying the car
- **WHEN** the setting is car first, the vehicle draws 10000 mA at 230 V, the grid reads 0 W and the battery +1150 W
- **THEN** the solar cap is 6000 mA at this reading and the hold starts, because only 5000 mA are allowed

#### Scenario: Battery power missing
- **WHEN** the setting is car first and the battery power is not configured
- **THEN** the solar cap is 0 mA with the reason that an input is missing

### Requirement: Battery first leaves a steady export
With the setting battery first, the aim SHALL be an export of 200 W. A home battery that still has room takes that export, so the car gives way to it.

#### Scenario: Battery still charging
- **WHEN** the setting is battery first, the vehicle does not charge, and the battery takes the whole surplus so that the grid reads between -100 and 100 W for one hour
- **THEN** charging does not start

#### Scenario: Battery full
- **WHEN** the battery is full and the grid reads -2000 W steadily
- **THEN** charging starts at 7 A

#### Scenario: Car charging when the battery wants power
- **WHEN** the vehicle draws 16000 mA in mode Solar, a battery with room keeps the grid at 0 W by taking less, and the grid power arrives every 30 s
- **THEN** the solar cap falls at each reading, reaches 6 A within 360 s, and charging pauses after the hold

#### Scenario: Accepted grid power is not used
- **WHEN** the setting is battery first with 1000 W of accepted grid power stored
- **THEN** the aim is still an export of 200 W, and charging does not start with less than 1580 W of export on one phase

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

### Requirement: The solar cap falls at the next reading
With the grid surplus, when a live reading shows more grid power than the aim, the solar cap SHALL fall in the same control turn to the current that this reading allows, and never below what the vehicle's highest current around the reading allows. One reading SHALL move the cap down once: neither time nor a message of another quantity SHALL apply it again.

#### Scenario: Cloud
- **WHEN** the reference is grid surplus, the vehicle draws 16000 mA at 230 V and a reading shows 1150 W of import
- **THEN** the solar cap is 11000 mA, more or less 1000 mA, within one control turn, and Nova sends the lower current as a decrease

#### Scenario: Reading held for 30 s
- **WHEN** the grid power arrives every 30 s, and voltage or other messages arrive every second between
- **THEN** the cap moves at most once per grid power reading

#### Scenario: Slow vehicle
- **WHEN** the meter sends a value every second and the vehicle takes 10 s to follow a lower current
- **THEN** the cap does not fall below the value that the first reading allowed, unless the house load changes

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

### Requirement: Enough sun is a target of 6 A or a car that imports nothing
A reading SHALL show enough sun when its target is at least 6000 mA. With the grid surplus it SHALL also do so when the grid power is not above the aim plus the accepted grid power while the vehicle draws 1000 mA or more, whatever the target. A vehicle current without a valid value for more than 15000 ms SHALL count as 0 mA here. Any other reading SHALL count as not enough sun.

#### Scenario: Current measured too low
- **WHEN** the surplus is 1500 W steadily, the vehicle draws 6 A, and the controller measures its current 10 % too low
- **THEN** charging starts once and never pauses for 3 hours

#### Scenario: No vehicle drawing
- **WHEN** 6 A are offered, the vehicle draws nothing, and the grid reads -800 W steadily
- **THEN** the solar cap is 6000 mA, then 0 mA one hold time after this reading, 15000 ms at least

#### Scenario: Charge finished
- **WHEN** the vehicle is full and draws nothing, and the sun sets
- **THEN** the solar cap is 0 mA one hold time after the surplus fell below 6 A

#### Scenario: Vehicle current lost, then the vehicle is full
- **WHEN** the vehicle draws 16000 mA, `$GG` gives no valid value from then on, the vehicle becomes full and the surplus falls to 0 W
- **THEN** the solar cap is 6000 mA at the first reading more than 15000 ms after the last valid `$GG`, then 0 mA one hold time after that reading, 15000 ms at least

#### Scenario: Vehicle current lost in full sun
- **WHEN** the vehicle draws all of a steady surplus of 3700 W, `$GG` gives no valid value from then on, and the hold is 300 s, or 0 s with a reading every 10 s
- **THEN** the current falls to 6 A, rises again to what the grid then shows, and charging never pauses

#### Scenario: Solar power for the car under 6 A
- **WHEN** the reference is solar power for the car and a reading shows 1300 W during a charge, with no accepted grid power
- **THEN** the hold starts, whatever the grid power reads

### Requirement: The hold never starts a charge
The hold SHALL apply only to a charge that runs, or while a start of Nova's is in progress, when the cap SHALL NOT be under 6000 mA even with a hold of 0 s. Before `$FE` or `$SB` is sent, a reading without enough sun or a missing one SHALL cancel the start. A pause of any other cause SHALL end the hold, and the next start SHALL need a steady surplus again.

#### Scenario: Load shedding pause during a hold
- **WHEN** load shedding pauses the charge during a hold, and its cap comes back 20 s later with no surplus
- **THEN** charging does not start again

#### Scenario: Surplus lost before the start
- **WHEN** the surplus was steady, Nova waits for the resume dwell, and a reading allows less than 6 A
- **THEN** no `$FE` is sent and the wait starts again

#### Scenario: Cloud while the current is being set
- **WHEN** the resume dwell has passed, `$SC` is sent and not answered yet, and a reading shows no surplus
- **THEN** the solar cap is 0 mA in that turn, no `$FE` and no `$SB` are sent, and the wait starts again

#### Scenario: Reading lost while the current is being set
- **WHEN** the resume dwell has passed, `$SC` is sent and not answered yet, and the grid power becomes `unavailable`
- **THEN** the solar cap is 0 mA in that turn, and no `$FE` and no `$SB` are sent

#### Scenario: Cloud right after the start command
- **WHEN** `$FE` was sent, no state was read since, and a reading shows power bought from the grid, with a hold of 0 s and no accepted grid power
- **THEN** the cap is 6000 mA until the next state reading, then 0 mA, and the pause that follows is Nova's own

### Requirement: A reading without a purchase is in doubt for 15 seconds
During a charge, a live grid power reading without enough sun that is not above the aim plus the accepted grid power SHALL NOT start the hold for 15000 ms, counted from the first such reading since the last enough one. In this doubt the solar cap SHALL be at most 6000 mA, and only a new grid power reading with enough sun SHALL end it without a hold.

#### Scenario: Fast meter with a hold of 0 s
- **WHEN** the surplus is 1450 W steadily, the meter reads every second without delay, `$GG` is one second late, the vehicle begins to draw at most 45 s after the start, and the hold is 0 s
- **THEN** charging starts once and never pauses

#### Scenario: Battery power during a doubt
- **WHEN** a grid reading begins a doubt with a hold of 0 s, the vehicle then draws 6 A, and only battery power is received, every second
- **THEN** the solar cap is 0 mA 15000 ms after that grid reading

#### Scenario: Surplus gone without a purchase
- **WHEN** the vehicle draws nothing and the grid reads 0 W from then on, with a hold of 0 s
- **THEN** the solar cap is 6000 mA, then 0 mA 15000 ms after the first of these readings, and not before

#### Scenario: Vehicle current lost after the start
- **WHEN** `$GG` gives no value any more after the start, the vehicle draws all of a surplus of 1450 W, and the hold is 0 s
- **THEN** the solar cap is 0 mA 15000 ms after the first reading without enough sun

#### Scenario: Doubtful and enough readings take turns
- **WHEN** for one hour a full vehicle leaves 1000 W of surplus for 14 s and 1500 W for 6 s, by turns, and then draws 6 A with 1000 W of surplus
- **THEN** the solar cap is 6000 mA for that hour without a relay cycle, and the hold starts at the first reading that shows power bought from the grid

### Requirement: A purchase or a missing value ends the doubt
When the 15000 ms of a doubt have passed, at a reading above the aim plus the accepted grid power, or when a needed input is not live, the hold SHALL start or go on at once, and its time SHALL count from the first reading of the doubt. The grid power SHALL be corrected for the battery as for the surplus, so measured battery power that the car takes counts like bought power. Any other pause or lower cap SHALL act at once.

#### Scenario: Battery feeding the car leaves no doubt
- **WHEN** the setting is battery first, the vehicle draws nothing, the grid reads -200 W, and the battery gives 10 W
- **THEN** the hold starts at this reading

#### Scenario: Battery power lost in a doubt
- **WHEN** a doubt began 5 s ago, the setting is car first or battery first, and the configured battery power becomes `unavailable`
- **THEN** the hold starts at once and counts from the first doubtful reading

#### Scenario: Full vehicle with little sun
- **WHEN** the vehicle becomes full, or draws less than 1000 mA, and the surplus stays at 800 W
- **THEN** charging pauses once after the hold, or after the doubt when it is longer, and does not start again

### Requirement: Only Nova's own start command puts a start in progress
A start SHALL be in progress from the moment a `$FE` or `$SB` of Nova's own is sent, a console one and the unlocking of a sleeping controller excluded, until the first reading other than 0x00 after its reply, or after its time to answer, a controller reboot, another closed gate or a pause, and at most 15000 ms. A local wake, a console `$FE` or the end of a fault SHALL NOT raise the solar cap from 0 mA.

#### Scenario: Delay timer at night
- **WHEN** during a solar pause at night the controller wakes by itself, and 0x00 then 0x03 are read
- **THEN** the solar cap stays 0 mA in every turn, and `$FS` is sent as for any pause

#### Scenario: Console wake at night
- **WHEN** a console `$FE` wakes the controller during a solar pause at night
- **THEN** the solar cap stays 0 mA, and Nova pauses the controller again

#### Scenario: End of a fault at night
- **WHEN** the controller leaves a fault by itself at night in mode Solar, and 0x00 then 0x03 are read
- **THEN** the solar cap stays 0 mA in every turn

#### Scenario: Controller that stays in state 0x00
- **WHEN** Nova's `$SB` or `$FE` is answered, every later reading shows 0x00, and the surplus is lost 1 s after it
- **THEN** the solar cap is 0 mA at the latest 15000 ms after the command was sent, with any hold time

#### Scenario: Start command sent again
- **WHEN** Nova's `$FE` gets no reply and is sent again 2000 ms later, with no state read and no surplus
- **THEN** the 15000 ms count from the first of them

#### Scenario: Lock released at night
- **WHEN** Nova releases the boot lock of a controller that sleeps for lack of sun
- **THEN** no start is in progress, and the solar cap stays 0 mA in every turn

#### Scenario: Reply that never comes
- **WHEN** Nova's `$FE` gets no reply, 0x03 is read before its time to answer has passed, and what allowed the start ends
- **THEN** the start stays in progress until the next reading after that time, then `$FS` is sent

### Requirement: Mode Solar always decides the charge it finds
Choosing mode Solar during a charge SHALL apply the surplus from the first control turn: lower current at once, hold, then pause, whoever started the charge. When the controller is read awake without a vehicle (state 0x01), there is no charge to hold: choosing mode Solar, or a change of settings that enters it again, SHALL set the solar cap to 0 mA until a steady surplus. A start of Nova's in progress SHALL go on, and a change of settings SHALL let the short charge of `vehicle-wake` go on.

#### Scenario: No sun
- **WHEN** a charge runs at 16 A in mode Normal, the grid imports 4000 W and the user chooses Solar
- **THEN** the current falls to 6 A within one control turn and charging pauses after the hold time

#### Scenario: Car plugged at night
- **WHEN** the mode is Solar, the short charge of `vehicle-wake` is off, there is no surplus and a vehicle is plugged in
- **THEN** no current is offered and no charge starts

#### Scenario: No vehicle yet
- **WHEN** the controller is awake without a vehicle in mode Normal, the user chooses Solar with no surplus or no live reading, and a vehicle is plugged in 30 s later
- **THEN** the solar cap is 0 mA from the first control turn, and the vehicle draws nothing until a steady surplus starts the charge

#### Scenario: Settings changed without a vehicle
- **WHEN** the sun started a charge without a vehicle, its hold runs, the installer changes the accepted grid power, and a vehicle is plugged in 30 s later without a surplus
- **THEN** the solar cap is 0 mA within one control turn of the change, and the vehicle draws nothing

#### Scenario: State 0x01 during a wake
- **WHEN** Nova's `$FE` was sent, a cloud comes, and 0x00, 0x01 then 0x03 are read
- **THEN** the solar cap is 6000 mA until the hold ends

#### Scenario: Enough sun
- **WHEN** a charge runs at 16 A in mode Normal, the grid exports 200 W and the user chooses Solar
- **THEN** the charge goes on without a pause, at 16 A or less

### Requirement: No recent reading pauses the charge
When a needed input is not live (no source, missing, error, older than the refresh delay, or waiting for its second reading), the solar cap SHALL never rise and no charge SHALL start. During a charge the cap SHALL be 6000 mA for what is left of the hold time, then 0 mA. The reason SHALL be the missing reading from the first control turn. A start of Nova SHALL have no hold.

#### Scenario: Meter stops
- **WHEN** the refresh delay is 90 s, the hold 300 s, and the last grid power is 91 s old during a solar charge
- **THEN** the current falls to 6 A at once with the reason that the reading is too old, and charging pauses 300 s later

#### Scenario: Bad value every two minutes
- **WHEN** a 10 s meter shows a steady surplus of 3500 W for 4 hours, except one `unavailable` every 120 s, with a hold of 300 s
- **THEN** no `$FS` is sent, the vehicle still charges at the end, and its current is above 6 A at some time between two bad values

#### Scenario: Bad and good values take turns
- **WHEN** a bad value arrives every 50 s during a charge, whatever the good values between them
- **THEN** charging pauses 300 s after the first bad value and does not start again while this lasts

#### Scenario: Cloud, then a dead meter
- **WHEN** the hold started 200 s ago for lack of sun and the grid power then becomes stale
- **THEN** charging pauses 100 s later, not 300 s

#### Scenario: Battery feed alone stops
- **WHEN** the setting is car first and only the battery power is stale during a charge
- **THEN** the current falls to 6 A with the reason that the reading is too old, and charging pauses after the hold

#### Scenario: Nova restarts during a solar charge
- **WHEN** Nova restarts in mode Solar while the vehicle charges
- **THEN** no current above 6 A is requested, charging pauses until the surplus is steady again, and the mode is still Solar

#### Scenario: Slow meter
- **WHEN** the meter sends a value every 540 s and the refresh delay is 90 s
- **THEN** charging does not start, and the reason says that the reading is too old

### Requirement: A solar pause follows Nova's pause and resume rules
A solar pause SHALL be a pause by Nova for a closed gate: resumed by itself after the 30 s dwell, handed over across a restart, and never ending a user pause by itself. A resume accepted while there is not enough sun SHALL turn it into a solar pause.

#### Scenario: Night
- **WHEN** the solar cap is 0 mA for 14 hours and the surplus is steady in the morning, with the vehicle plugged
- **THEN** exactly one `$FE` is sent, with no action of the user

#### Scenario: Restart in the night
- **WHEN** Nova restarts, by command or by its watchdog, during a solar pause, with the controller powered
- **THEN** the pause is still Nova's and charging starts by itself in the morning

#### Scenario: Stop at the charger in the night
- **WHEN** during a solar pause the controller is read awake by its own action, then asleep before any new `$FS` of Nova
- **THEN** the sun does not resume it, and the status says "paused by Nova (user pause)"

#### Scenario: Stop that Nova cannot see
- **WHEN** during a solar pause something stops the controller that is already asleep, with no other state read
- **THEN** the pause stays Nova's own, and the sun ends it

#### Scenario: Power cut during a user pause
- **WHEN** the user paused at 17:00 in mode Solar, and the power of Nova and the controller is cut and comes back at 03:00
- **THEN** no charge starts in the night, the status is a pause by Nova, and the car starts with the morning's steady surplus

#### Scenario: Power cut in mode Off
- **WHEN** the user chose Off at 17:00 and the power is cut and comes back at 03:00
- **THEN** the mode is still Off and the morning's surplus starts nothing

#### Scenario: Resume in the evening, sun in the morning
- **WHEN** the user paused at 17:00, resumes at 21:00 without sun, and the surplus is steady the next morning
- **THEN** exactly one `$FE` is sent in the morning

### Requirement: The first current is the solar current
When a solar charge starts, the current in force, known from the controller, SHALL NOT be above the solar current before the controller is woken or its boot lock released. When the controller refuses a raise and answers with the lower current in force (`$NK n`), the start SHALL go on at that current.

#### Scenario: Wake in the morning
- **WHEN** the charge resumes with a solar cap of 7000 mA, an installer maximum of 32000 mA and 1000 W of accepted grid power
- **THEN** `$SC 7 V` is answered before `$FE` is sent, and no higher `$SC` is sent before the next rise of the cap

#### Scenario: Raise refused with the current in force
- **WHEN** the controller sleeps at 6 A, the solar cap becomes 7000 mA, and `$SC 7 V` is answered `$NK 6`
- **THEN** `$FE` is sent after the dwell, and the charge starts at 6 A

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

### Requirement: Relay cycles are bounded
A solar pause SHALL be followed by a start at least 60 s of steady surplus and the resume dwell later, so that charge starts are at most 40 per hour with a hold of 0 s and at most 10 per hour with a hold of 300 s, whatever the readings, missing or bad ones included.

#### Scenario: Worst case
- **WHEN** the export, bad values and silences alternate in any pattern for 4 hours with a hold of 300 s
- **THEN** at most 40 `$FE` are sent

#### Scenario: Relay bound is not met by doing nothing
- **WHEN** 140 s of steady surplus and 320 s without repeat for 4 hours, with a 1 s meter and a hold of 300 s
- **THEN** between 25 and 40 `$FE` are sent

### Requirement: Solar never weakens load shedding
For the same readings, vehicle current and commanded current, the load shedding cap SHALL be the same in mode Solar as in mode Normal. The lower of the two caps SHALL apply.

#### Scenario: Both on
- **WHEN** load shedding is on with a 6000 W limit, the mode is Solar and any recorded day is replayed
- **THEN** the load shedding cap follows its own rules, and the permitted current is never above either cap

#### Scenario: Load after a solar pause
- **WHEN** the power limit is 9000 W, a solar pause lasted 200 s with the house at 4000 W, and a reading then shows 7500 W, at 230 V on one phase
- **THEN** the load shedding cap is 6521 mA in the turn that reads it

#### Scenario: Overload no worse than in mode Normal
- **WHEN** the same random house loads run in mode Normal and with a solar cap that changes at random, in 60 pairs of runs of 4 hours
- **THEN** in 95 % of the pairs no single time over the limit takes more than 5 % more energy above the limit than the worst one of its run in mode Normal, and in no pair more than 5 % more than the worst one of all runs in mode Normal

#### Scenario: Load just after a solar fall
- **WHEN** the power limit is 9000 W, the solar cap falls from 32000 to 16000 mA, and the house takes 8000 W more within the next 8 s
- **THEN** the overload ends at the first grid reading received at least 10 s after the fall and measured after the load came, once the vehicle has followed

#### Scenario: Meter lost with both on
- **WHEN** load shedding is on with the fallback `stop` and the grid power becomes stale during a solar charge
- **THEN** charging pauses at once by load shedding, without the solar hold

### Requirement: Solar charging writes nothing by itself
Readings, caps, holds and solar pauses SHALL never be written to flash. Only a change of the mode or of the settings by a person SHALL.

#### Scenario: Cloudy day
- **WHEN** a recorded cloudy day is replayed in mode Solar with a home battery
- **THEN** no record is written, except the energy meter's own

### Requirement: A charge handed over by the clock needs sun at once
When a slot, the goal or a Boost ends during a charge and the sun decides from then on, the charge SHALL go on only if the needed readings are live and the latest ones are enough for 6 A. Otherwise the solar cap SHALL be 0 mA in the same control turn, without the hold. A charge that goes on SHALL follow every rule of a charge in mode Solar. A mode change by the user SHALL keep "Mode Solar always decides the charge it finds".

#### Scenario: Slot ends at night
- **WHEN** the sun option is on, a charge runs, and the slot ends at 06:00 with no surplus
- **THEN** the charge pauses at once, not after the hold

#### Scenario: Boost ends in full sun
- **WHEN** a Boost ends in mode Solar while the surplus allows 9 A
- **THEN** the charge goes on without a pause, at no more than the current it had

#### Scenario: No recent reading
- **WHEN** a slot ends during a charge and the grid power is not live
- **THEN** the solar cap is 0 mA and the charge pauses

### Requirement: The sun rules hold wherever the sun decides
Every requirement of `solar-divert` written for mode Solar SHALL hold in mode Scheduled while the sun decides, in a slot whose goal is reached included. None SHALL hold while it does not: during a Boost, or in a slot whose goal is not reached.

#### Scenario: Cloud outside the slots
- **WHEN** the mode is Scheduled, the sun decides, and a cloud takes the surplus during a charge
- **THEN** the charge holds at 6 A for the set time, then pauses, as in mode Solar

#### Scenario: Goal reached by the sun before the slot
- **WHEN** the sun gave the whole goal before noon, a slot starts at noon, and a cloud takes the surplus at 13:00
- **THEN** the charge does not change at noon, holds at 6 A for the set time from the cloud on, then pauses
