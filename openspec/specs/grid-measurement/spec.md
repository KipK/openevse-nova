# grid-measurement Specification

## Purpose

Defines which grid readings received from outside the charger Nova accepts, and how long each one stays in use. It covers the effective grid voltage, which feeds the energy meter and the controller's own figures.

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

### Requirement: Only the MQTT hand-off builds grid readings
No code outside the MQTT hand-off SHALL construct a grid reading or change its receive time or its retained mark, so that no consumer can make a reading look live or newer than it is.

#### Scenario: A consumer builds a reading
- **WHEN** a source file outside the MQTT hand-off constructs a live or retained grid reading
- **THEN** the host test suite fails
