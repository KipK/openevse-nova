# grid-measurement Specification

## Purpose

Defines which grid readings received from outside the charger Nova accepts, and how long each one stays in use. It covers the effective grid voltage, which feeds the energy meter and the controller's own figures, and the grid power, phase currents and dynamic power limit that load shedding uses.

## Requirements

### Requirement: The effective voltage is the last usable measured voltage
Nova SHALL use as the effective grid voltage the last usable voltage reading received since boot and since the last change of the MQTT settings, and the configured nominal voltage while there is none. A usable reading SHALL stay in use, without any age limit, until a newer usable reading replaces it. Nova SHALL report with the effective voltage its source, `measured` or `nominal`, and for a measured voltage the time its reading was received.

#### Scenario: No reading yet
- **WHEN** the nominal voltage is 230000 mV and no voltage reading was received since boot
- **THEN** the effective voltage is 230000 mV with source `nominal`

#### Scenario: Live reading
- **WHEN** a live voltage reading of 236400 mV is received
- **THEN** the effective voltage is 236400 mV with source `measured`

#### Scenario: No expiry
- **WHEN** the last usable reading, 236400 mV, was received 3 h ago and the broker has been unreachable since
- **THEN** the effective voltage is still 236400 mV with source `measured` and its receive time 3 h ago

#### Scenario: MQTT settings changed
- **WHEN** the effective voltage is a measured 236400 mV and the installer stores new MQTT settings
- **THEN** the effective voltage is the nominal voltage with source `nominal` until the next live usable reading

#### Scenario: MQTT disabled
- **WHEN** the installer disables MQTT while the effective voltage is measured
- **THEN** the effective voltage is the nominal voltage with source `nominal`

### Requirement: Only live readings within the mains range are usable
A voltage reading SHALL be usable only when it was received live, not as a retained replay, and its value is within 80000 to 480000 mV. A retained replay, a payload error and an out-of-range value SHALL leave the effective voltage unchanged.

#### Scenario: Payload error after a usable reading
- **WHEN** the effective voltage is a measured 236400 mV and the voltage topic then carries `unavailable`
- **THEN** the effective voltage stays 236400 mV with source `measured`

#### Scenario: Out-of-range value
- **WHEN** no usable reading exists, the nominal voltage is 230000 mV and a live reading of 500000 mV is received
- **THEN** the effective voltage stays 230000 mV with source `nominal`

#### Scenario: Retained replay ignored
- **WHEN** "use retained values" is on and the broker replays a retained voltage of 241000 mV after a connect, with no live reading yet
- **THEN** the effective voltage is the nominal voltage with source `nominal`

#### Scenario: Retained replay after a live reading
- **WHEN** "use retained values" is on, the effective voltage is a measured 236400 mV received at t, and after a reconnect the broker replays a retained 241000 mV
- **THEN** the effective voltage stays 236400 mV with source `measured` and receive time t

#### Scenario: Bounds of the range
- **WHEN** live readings of 80000 mV, then 480000 mV, then 480001 mV are received
- **THEN** the effective voltage is 80000 mV, then 480000 mV, then still 480000 mV

### Requirement: Only the shared input hand-off builds grid readings
No code outside the shared MQTT and HTTP hand-off SHALL construct a grid reading or change its receive time or its retained mark, so that no consumer can make a reading look live or newer than it is.

#### Scenario: A consumer builds a reading
- **WHEN** a source file outside the shared MQTT and HTTP hand-off constructs a live or retained grid reading
- **THEN** the host test suite fails

#### Scenario: An HTTP reading
- **WHEN** a selected HTTP input receives a valid sample
- **THEN** only the shared interface constructs the live reading with Nova's receipt time and the same units as MQTT

### Requirement: Grid power and currents are live only when fresh and plausible
A grid power, battery power, solar power or grid current reading SHALL count as live only when it came from a live message, holds a number, lies in the plausible range (power −500,000 to 500,000 W, current magnitude at most 1,000 A) and was received at most the refresh delay ago. Each quantity SHALL have its own status; a reading of one quantity SHALL NOT refresh another.

#### Scenario: Reading within the refresh delay
- **WHEN** the refresh delay is 60 s and the newest grid power reading, live and 4200000 mW, was received 59000 ms ago
- **THEN** grid power is live with 4200 W

#### Scenario: Reading past the refresh delay
- **WHEN** the refresh delay is 60 s and the newest grid power reading was received 61000 ms ago
- **THEN** grid power is stale

#### Scenario: Live current does not refresh power
- **WHEN** the L1 current is received every 2 s and the grid power was last received 61000 ms ago with a 60 s refresh delay
- **THEN** L1 is live and grid power is stale

#### Scenario: Implausible power
- **WHEN** a live grid power reading of 900000 W arrives
- **THEN** grid power is in error and that value is never used

#### Scenario: Grid power does not refresh battery power
- **WHEN** the grid power is received every 10 s and the battery power was last received 61000 ms ago with a 60 s refresh delay
- **THEN** grid power is live and battery power is stale

### Requirement: An error ends a live input at once
A payload error or an implausible value received for grid power or a grid current SHALL put that quantity in error from the control turn that reads it, and the earlier value SHALL no longer be used.

#### Scenario: Source unavailable
- **WHEN** grid power is live at 3000 W and the payload `unavailable` arrives on its topic
- **THEN** grid power is in error within 1000 ms and 3000 W is no longer used

### Requirement: Two spaced live readings make an input live again
After a restart of Nova, a settings revision change, or a period stale or in error, grid power or a grid current SHALL become live again only after two valid live readings whose receive times are at least 5000 ms apart, the newer one within the refresh delay. From the first of them until then it SHALL be waiting. A change of the refresh delay SHALL NOT make a stale quantity live without them.

#### Scenario: Boot with readings arriving
- **WHEN** Nova starts and live grid power readings arrive at 1000 ms and 3000 ms after the first message
- **THEN** grid power is waiting, and becomes live with a reading received 5000 ms or more after the first one

#### Scenario: Replay burst after a source restart
- **WHEN** grid power was stale and three live messages arrive within 200 ms
- **THEN** grid power is waiting, not live

#### Scenario: Error then recovery
- **WHEN** grid power is in error and two valid live readings arrive 6000 ms apart
- **THEN** grid power is live from the second reading

#### Scenario: Meter slower than the refresh delay
- **WHEN** the refresh delay is 60 s and live grid power readings arrive every 90 s
- **THEN** grid power is never live

#### Scenario: Refresh delay raised while stale
- **WHEN** grid power is stale, last received 70000 ms ago with a 60 s refresh delay, and the installer stores a refresh delay of 300 s
- **THEN** grid power stays stale until a new valid live reading, and becomes live only with a second one at least 5000 ms after it

### Requirement: Retained grid power and currents never count as fresh
A grid power or grid current reading stored from a retained message SHALL NOT make the quantity live, SHALL NOT refresh it and SHALL NOT count toward the two readings that make it live again. It SHALL be kept as the quantity's retained value, for lowering only, until a valid live reading of that quantity, a settings revision change or a restart. The last live value SHALL keep its own receive time.

#### Scenario: Boot with only retained readings
- **WHEN** "use retained values" is on and Nova starts with only retained grid power and current readings
- **THEN** every grid power and current input is waiting

#### Scenario: Replay after a reconnect
- **WHEN** grid power is live at 3000 W, received 10000 ms ago, and the session reconnects and receives a retained 500 W
- **THEN** grid power stays live at 3000 W with a receive age of 10000 ms or more, and 500 W is kept as its retained value

#### Scenario: Live reading after a retained one
- **WHEN** grid power has a retained value of 7000 W and a live 2000 W arrives
- **THEN** the retained value is dropped

### Requirement: The dynamic power limit only lowers and never expires
A dynamic power limit reading SHALL be used whether it came from a live or a retained message, SHALL NOT expire, and SHALL need no second reading. A payload error or a value outside 0 to 500,000 W SHALL leave it unchanged. Without a valid reading since boot or the last settings revision change it SHALL read as absent.

#### Scenario: Retained limit at connection
- **WHEN** the broker replays a retained `4000` on the dynamic power limit topic
- **THEN** the dynamic power limit is 4000 W

#### Scenario: Old limit kept
- **WHEN** the dynamic power limit was received as 4000 W ten hours ago and nothing has arrived since
- **THEN** the dynamic power limit is still 4000 W

#### Scenario: Unavailable limit
- **WHEN** the dynamic power limit is 4000 W and the payload `unavailable`, then `600000`, arrives on its topic
- **THEN** the dynamic power limit is still 4000 W

### Requirement: A settings revision change resets every grid input
When a stored MQTT connection or measurement change advances the meter revision, every kept value, receive time and status of grid power, battery power, solar power, the grid currents and the dynamic power limit SHALL be dropped in the same control turn, and every power and current input SHALL be waiting.

#### Scenario: Topic changed during a charge
- **WHEN** grid power and L1 are live and the installer stores new MQTT settings
- **THEN** grid power and L1 are waiting in the next control turn, and no reading received before the store is used after it; only the shedding cap already in force stays, and it cannot rise

#### Scenario: Replacing the meter
- **WHEN** the installer replaces live grid power over MQTT with HTTP
- **THEN** readings from before the store cannot count towards recovery, even when a late MQTT packet arrives, and the first HTTP value alone cannot raise the cap

### Requirement: Battery power is a signed input
Nova SHALL take the home battery power in W, positive while the battery discharges and negative while it charges, by the same rules as grid power: plausible range, error, two spaced readings to become live, retained readings never fresh.

#### Scenario: Battery charging
- **WHEN** the payloads `-1500` and `-1500` arrive live on the battery power topic 10 s apart
- **THEN** battery power is live with -1500 W, a battery that takes 1500 W

#### Scenario: Retained battery power
- **WHEN** "use retained values" is on and only a retained battery power was received
- **THEN** battery power is not live

### Requirement: Solar power for the car is a power input
Nova SHALL take the solar power for the car, in W, by the same rules as grid power: plausible range, error, two spaced readings to become live, retained readings never fresh.

#### Scenario: Source off at night
- **WHEN** the source stops sending at sunset
- **THEN** the solar power for the car is stale after the refresh delay

### Requirement: The new inputs are configured like the grid measurements
Battery power and solar power for the car SHALL each be configured, validated, cleared and shown with their latest reading the same way as the other grid measurements. One that is not configured SHALL never be received.

#### Scenario: Battery power not configured
- **WHEN** only the grid power is configured
- **THEN** battery power and solar power for the car read as missing, and nothing else changes

### Requirement: Load shedding and solar share one refresh delay
The refresh delay SHALL be one stored value, used for every power and current input by load shedding and by solar charging.

#### Scenario: Changed for solar
- **WHEN** load shedding is on with a 90 s delay and the installer stores a 60 s delay with the solar settings
- **THEN** load shedding also judges its inputs with 60 s

### Requirement: One validity policy for both transports
A live HTTP reading SHALL follow the same plausibility, freshness and recovery rules as a live MQTT reading of the same quantity. The refresh delay SHALL apply independently to power and phase current inputs. The last usable voltage and dynamic power limit SHALL retain their existing lifetime until replaced, a meter revision change or restart.

#### Scenario: Two readings after loss
- **WHEN** HTTP grid power resumes after staleness at 0 ms, 4999 ms and 5000 ms with a 60 s refresh delay and no L2 report
- **THEN** grid power is waiting through 4999 ms and live at 5000 ms, and L2 remains stale if it was stale

#### Scenario: Vehicle source changed
- **WHEN** only the vehicle source changes while a dynamic power limit is in force
- **THEN** the limit, meter values, their receive times and the meter revision are unchanged

### Requirement: The overrun signal is on only after a live message
The overrun signal SHALL be on from one live message that says on until a live message that says off, a payload error or null, a meter settings revision change, a restart, or 900 s without another live message that says on. A retained message SHALL never change it. The refresh delay SHALL NOT apply to it. The loss of the broker SHALL NOT change it.

#### Scenario: Source that dies with the signal on
- **WHEN** a live `ON` is received and nothing arrives after it
- **THEN** the signal is on for 900 s after its receipt, then off

#### Scenario: Source that sends with each meter message
- **WHEN** a live `ON` is received every 30 s for one hour
- **THEN** the signal stays on for the whole hour

#### Scenario: Source unavailable
- **WHEN** the signal is on and `unavailable` arrives on its topic, or null over HTTP
- **THEN** the signal is off within 1000 ms and no fallback applies

#### Scenario: Restart of Nova
- **WHEN** the signal is on and Nova restarts
- **THEN** the signal is off until the next live message that says on

#### Scenario: Off missed during a broker restart
- **WHEN** the signal is on, the broker restarts, and the message that says off is sent while Nova is disconnected
- **THEN** the signal goes off at the next live message that says off, and at the latest 900 s after the last one that said on
