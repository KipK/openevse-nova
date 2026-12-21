## ADDED Requirements

### Requirement: The UI says where the voltage comes from
The charge details SHALL show the voltage from `measurements.voltage_mv` with a plain label of its source: measured by the meter, with the age of the reading, or the configured value. The installer system page SHALL say, next to the nominal voltage field, that this value is used only while no measured voltage arrives and that a measured voltage is the voltage of one phase, and SHALL show the measured voltage when one is in use.

#### Scenario: Measured voltage
- **WHEN** the state shows `voltage_mv` 236400 with `voltage_source` `measured` and `age_ms` 42000
- **THEN** the charge details read about 236 V, marked as measured less than a minute ago

#### Scenario: Configured voltage
- **WHEN** the state shows `voltage_source` `nominal`
- **THEN** the charge details mark the voltage as the configured value

#### Scenario: Installer system page with a measured voltage
- **WHEN** the installer opens the system page while `voltage_source` is `measured` at 236400 mV
- **THEN** the page shows the measured 236 V next to the nominal voltage field and says the field applies only without a measured voltage, and that a measured voltage is the voltage of one phase
