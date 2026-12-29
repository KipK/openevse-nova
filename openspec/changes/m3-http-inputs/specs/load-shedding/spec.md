# load-shedding Delta Specification

## RENAMED Requirements

- FROM: `### Requirement: A limit that is set needs its topics`
- TO: `### Requirement: A limit that is set needs its inputs`

## MODIFIED Requirements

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
