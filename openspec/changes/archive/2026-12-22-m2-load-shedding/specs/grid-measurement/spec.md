# Spec Delta

## ADDED Requirements

### Requirement: Grid power and currents are live only when fresh and plausible
A grid power or grid current reading SHALL count as live only when it came from a live message, holds a number, lies in the plausible range (power −500,000 to 500,000 W, current magnitude at most 1,000 A) and was received at most the shedding refresh delay ago. Each quantity SHALL have its own status; a reading of one quantity SHALL NOT refresh another.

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
When the MQTT settings revision changes, every kept value, receive time and status of grid power, the grid currents and the dynamic power limit SHALL be dropped in the same control turn, and every grid power and current input SHALL be waiting.

#### Scenario: Topic changed during a charge
- **WHEN** grid power and L1 are live and the installer stores new MQTT settings
- **THEN** grid power and L1 are waiting in the next control turn, and no reading received before the store is used after it; only the shedding cap already in force stays, and it cannot rise
