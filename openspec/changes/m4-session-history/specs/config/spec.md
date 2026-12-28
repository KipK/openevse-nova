## MODIFIED Requirements

### Requirement: Factory reset erases in a safe order
A factory reset SHALL store mode Off, then erase the session history, then the energy meter, installer, user, system, MQTT, vehicle, access-point password and credentials records in that order, retrying a failed step until it succeeds (the history: 3 times at most), then restart Nova. An interrupted reset SHALL never leave a unit commissioned and unclaimed, nor charge once mode Off is stored. User commands SHALL be refused meanwhile, and a step that keeps failing SHALL be reported.

#### Scenario: Reset interrupted after mode Off is stored
- **WHEN** power is lost after the Off user record is stored and before the installer record is erased
- **THEN** after restart the unit is commissioned and claimed, in mode Off, and no charge is requested

#### Scenario: Reset step keeps failing
- **WHEN** the store of mode Off or the erase of a record fails 3 times in a row during a factory reset
- **THEN** the warning "reset stalled" is exposed, the step is retried every 1000 ms, and no later step runs before it succeeds

#### Scenario: Reset interrupted after the installer record
- **WHEN** power is lost after the installer record is erased and before the credentials record is erased
- **THEN** after restart the gate is closed, the PIN is still required, and no claim is possible

#### Scenario: Reset completed
- **WHEN** a factory reset completes
- **THEN** no record exists, the unit is unclaimed, the energy meter reads 0 Wh, MQTT is disabled, no vehicle topic is set, and no charge is requested until commissioning

#### Scenario: Meter erased by the reset
- **WHEN** a factory reset completes on a unit whose meter held 1235000 Wh
- **THEN** after the restart the total energy is 0 Wh and the warning `energy_meter_unreadable` is not exposed

#### Scenario: MQTT password erased by the reset
- **WHEN** a factory reset completes on a unit with an MQTT password stored
- **THEN** after the restart `password_set` is false and no MQTT connection is attempted

#### Scenario: History that cannot be erased
- **WHEN** the erase of a history sector fails 3 times in a row during a factory reset
- **THEN** the reset goes on with the next step, and the warning "reset stalled" is not exposed
