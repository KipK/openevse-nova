## MODIFIED Requirements

### Requirement: Power uses every phase of the charger
Nova SHALL compute the charging power in W as the effective grid voltage of `grid-measurement` times the current from the last `$GG` reading times the installer phase count (1 or 3). Nova SHALL assume that the vehicle draws on every phase of the charger and, in three-phase, the same current on each. The power SHALL have the age and staleness of the current reading it comes from, and SHALL be absent when that current is absent, negative or above 80000 mA.

#### Scenario: Three-phase charge
- **WHEN** the phase count is 3, the effective voltage the nominal 230000 mV and the last current reading 16000 mA
- **THEN** the power is 11040 W

#### Scenario: Single-phase charge
- **WHEN** the phase count is 1, the effective voltage the nominal 230000 mV and the last current reading 16000 mA
- **THEN** the power is 3680 W

#### Scenario: Measured voltage
- **WHEN** the phase count is 1, the effective voltage a measured 240000 mV and the last current reading 16000 mA
- **THEN** the power is 3840 W

#### Scenario: Stale current
- **WHEN** the last current reading is stale
- **THEN** the power is stale with the same age

## ADDED Requirements

### Requirement: Energy uses the voltage in force at each reading
Nova SHALL integrate each counted `$GG` reading with the effective grid voltage in force when that reading is counted, so that a change of the effective voltage changes only the energy counted after it.

#### Scenario: Voltage changes during a charge
- **WHEN** a single-phase charge at 16000 mA runs 30 min at a nominal 230000 mV, then 30 min at a measured 240000 mV
- **THEN** the session energy grows by 1840 Wh then 1920 Wh, 3760 Wh in all (within 1 Wh)
