## MODIFIED Requirements

### Requirement: State resource
`GET /api/v1/state` SHALL return the charger's canonical state: status, mode, user, installer, permitted and binding limits, closed gates, requested current, measurements with their age and staleness, the energy meter, resume delay, clock status, commissioning and PIN status, warnings, the settings revision and the last event sequence number.

#### Scenario: Requested, effective and measured current
- **WHEN** the user limit is 16000 mA, the cable cap 20000 mA and the controller reports 15800 mA
- **THEN** the state shows permanent_ma 16000, permitted_ma 16000 with binding "user", and a measured current_ma of 15800 with its age_ms

#### Scenario: Never-observed measurement
- **WHEN** no temperature reading was ever received
- **THEN** temperature_ddegc is null

## ADDED Requirements

### Requirement: State reports the effective voltage
The state SHALL report in `measurements.voltage_mv` the effective grid voltage used by the energy meter, never the controller's `$GG` voltage, and never null, and in `measurements.voltage_source` its source, `measured` or `nominal`. A measured voltage SHALL carry the age since its reading was received, and its age SHALL never make it stale. A nominal voltage SHALL carry `age_ms` 0. Either SHALL be `stale` only when the charger snapshot is older than its maximum age, as every measurement then is.

#### Scenario: Measured voltage
- **WHEN** the effective voltage is a measured 236400 mV received 42000 ms ago
- **THEN** `measurements.voltage_mv` is `{"value": 236400, "age_ms": 42000, "stale": false}` and `measurements.voltage_source` is `measured`

#### Scenario: Nominal voltage
- **WHEN** no usable voltage reading exists and the nominal voltage is 230000 mV
- **THEN** `measurements.voltage_mv` is `{"value": 230000, "age_ms": 0, "stale": false}` and `measurements.voltage_source` is `nominal`

#### Scenario: Voltage when Nova is stalled
- **WHEN** the effective voltage is a measured 236400 mV and the charger snapshot is older than its maximum age
- **THEN** `measurements.voltage_mv` is 236400 with `stale` true and `measurements.voltage_source` is `measured`
