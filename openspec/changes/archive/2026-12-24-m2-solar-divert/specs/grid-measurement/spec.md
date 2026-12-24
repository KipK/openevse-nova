# Spec Delta

## ADDED Requirements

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

## MODIFIED Requirements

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

### Requirement: A settings revision change resets every grid input
When the MQTT settings revision changes, every kept value, receive time and status of grid power, battery power, solar power, the grid currents and the dynamic power limit SHALL be dropped in the same control turn, and every power and current input SHALL be waiting.

#### Scenario: Topic changed during a charge
- **WHEN** grid power and L1 are live and the installer stores new MQTT settings
- **THEN** grid power and L1 are waiting in the next control turn, and no reading received before the store is used after it; only the shedding cap already in force stays, and it cannot rise
