# Spec Delta

## ADDED Requirements

### Requirement: The installer sets the phase count
The installer record SHALL hold the charger's phase count, 1 or 3, with the installer maximum. Commissioning SHALL require it. Once stored, it SHALL apply without a restart. It SHALL change no current limit: installer and user limits stay currents per phase. An installer record written before the phase count existed SHALL read as single-phase.

#### Scenario: Commissioning stores the phase count
- **WHEN** the installer commissions a fresh unit with 32000 mA and a phase count of 3
- **THEN** the installer record holds 32000 mA and 3 phases, and the gate opens

#### Scenario: Switch to three-phase
- **WHEN** the installer stores a phase count of 3 during a charge at 16000 mA
- **THEN** the next power and energy figures use 3 phases and the charging current stays 16000 mA

#### Scenario: Record from before the phase count
- **WHEN** the golden version-1 installer record with 32000 mA is loaded
- **THEN** the installer maximum is 32000 mA and the phase count is 1

### Requirement: A phase count not chosen by the installer is marked defaulted
Nova SHALL mark the phase count as defaulted when it was read from an installer record without a phase count or when the installer record is unreadable, until a PUT stores an explicit count in the new record format. A defaulted or unknown phase count SHALL count as 3 for any future power limit; only an explicit count SHALL count as itself.

#### Scenario: Unreadable installer record
- **WHEN** the installer record fails its integrity check at start
- **THEN** the phase count reads 1 and is marked defaulted

#### Scenario: Single-phase stored before the image mark
- **WHEN** a single-phase PUT is stored before the image mark, in the record format without a phase count
- **THEN** the phase count stays marked defaulted, in the same boot and after a restart

## MODIFIED Requirements

### Requirement: Installer and system settings are validated
Nova SHALL accept an installer maximum of 6000 to 80000 mA, a phase count of 1 or 3, and a nominal voltage of 100000 to 260000 mV, and SHALL refuse other values with the field name and its bounds, storing nothing. The nominal voltage is the voltage per phase, line to neutral in three-phase. The controller heartbeat interval SHALL NOT be configurable in this version.

#### Scenario: Installer maximum too high
- **WHEN** an installer maximum of 100000 mA is submitted
- **THEN** it is refused with field "max_current_ma" and bounds 6000 to 80000 mA, and the stored record is unchanged

#### Scenario: Voltage too low
- **WHEN** a nominal voltage of 50000 mV is submitted
- **THEN** it is refused with field "nominal_voltage_mv" and bounds 100000 to 260000 mV

#### Scenario: Two phases
- **WHEN** a phase count of 2 is submitted
- **THEN** it is refused with field "phases" and the allowed values 1 and 3, and the stored record is unchanged

### Requirement: Factory reset erases in a safe order
A factory reset SHALL store mode Off, then erase the energy meter, installer, user, system, access-point password and credentials records in that order, retrying a failed step until it succeeds, then restart Nova. An interrupted reset SHALL never leave a unit commissioned and unclaimed, nor charge once mode Off is stored. User commands SHALL be refused while it runs, and a step that keeps failing SHALL be reported.

#### Scenario: Reset interrupted after mode Off is stored
- **WHEN** power is lost after the Off user record is stored and before the installer record is erased
- **THEN** after restart the unit is commissioned and claimed, in mode Off, and no charge is requested

#### Scenario: Reset step keeps failing
- **WHEN** a step of a factory reset fails 3 times in a row
- **THEN** the warning "reset stalled" is exposed, the step is retried every 1000 ms, and no later step runs before it succeeds

#### Scenario: Reset interrupted after the installer record
- **WHEN** power is lost after the installer record is erased and before the credentials record is erased
- **THEN** after restart the gate is closed, the PIN is still required, and no claim is possible

#### Scenario: Reset completed
- **WHEN** a factory reset completes
- **THEN** no record exists, the unit is unclaimed, the energy meter reads 0 Wh, and no charge is requested until commissioning

#### Scenario: Meter erased by the reset
- **WHEN** a factory reset completes on a unit whose meter held 1235000 Wh
- **THEN** after the restart the total energy is 0 Wh and the warning `energy_meter_unreadable` is not exposed
