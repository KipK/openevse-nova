## ADDED Requirements

### Requirement: Info reports the controller health
`GET /api/v1/info` and the `info` message SHALL include `controller.health` with `fault_counts` (`gfci`, `ground`, `stuck_relay`, or null until read) and `safety_checks` (one member per check: true, false or null when not reported). `controller` itself stays null until the version is read. A change SHALL send a new `info` message.

#### Scenario: Counter rises
- **WHEN** a missing ground is counted while a client is connected to the stream
- **THEN** an `info` message with the new count is sent

#### Scenario: Controller not read yet
- **WHEN** Nova has read the version of the controller but neither its counters nor its settings
- **THEN** `fault_counts` is null and every safety check is null

### Requirement: State reports the thermal reduction
The state SHALL include `limits.temperature_ma`: the current applied by the controller while the charge is reduced by temperature, otherwise null. It SHALL NOT be a member of `limits.caps`. The warnings SHALL include `temperature_limited` and `safety_check_disabled` while they are active.

#### Scenario: Reduced to 12 A
- **WHEN** the charge is reported as reduced to 12000 mA by temperature
- **THEN** `limits.temperature_ma` is 12000, `warnings` holds `temperature_limited`, and `permitted_ma` is unchanged

#### Scenario: Link lost while reduced
- **WHEN** the link goes down during a thermal reduction
- **THEN** `limits.temperature_ma` is null

#### Scenario: Core stalled while reduced
- **WHEN** the state is outdated because the core stopped publishing during a thermal reduction
- **THEN** `limits.temperature_ma` is null and `temperature_limited` is not in `warnings`

#### Scenario: Widest state
- **WHEN** every warning is active and every member has its widest value
- **THEN** the state is still sent whole
