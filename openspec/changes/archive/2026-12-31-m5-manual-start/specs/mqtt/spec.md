## MODIFIED Requirements

### Requirement: The charge enabled state
Nova SHALL publish `charge_enabled`: `OFF` while only a resume, permission or leaving mode Off lets the car charge (mode Off, a user pause, a reached session limit, RFID closed, a wait for a manual start), `ON` otherwise, also while Nova waits by itself (closed gate, minimum off time, schedule, sun), and `None` while `status` is `unknown`. While `status` is `fault` or `disabled` there is no pause reason: a user pause then reads `ON` until the status says it again.

#### Scenario: User pause reads off
- **WHEN** the user paused the charge, with or without a car connected, also while a gate is closed or the minimum off time runs
- **THEN** once the controller sleeps, `charge_enabled` publishes `OFF`

#### Scenario: Stopped by something else
- **WHEN** mode Off is set, the controller was stopped by something else, or the session limit is reached
- **THEN** `charge_enabled` publishes `OFF`

#### Scenario: Nova waits by itself
- **WHEN** nothing but a closed gate other than RFID and the manual start, the minimum off time, the schedule or the sun keeps the car from charging
- **THEN** `charge_enabled` publishes `ON`

#### Scenario: Controller unknown
- **WHEN** `status` is `unknown`
- **THEN** `charge_enabled` publishes `None`

#### Scenario: Permission missing
- **WHEN** a connected car waits for a badge and status is known
- **THEN** the switch shows `OFF` and `closed_gates` includes `rfid`

#### Scenario: Home Assistant start
- **WHEN** commands are enabled, only RFID is closed and Home Assistant sends a live `ON` for the connected car after minimum off time
- **THEN** with remote start off Nova reports `gate_closed` and stays `OFF`, and with it on Nova grants access and publishes `ON`

#### Scenario: Waiting for a manual start
- **WHEN** a connected car waits by `manual-start`, commands are enabled, and Home Assistant sends a live `ON`
- **THEN** `charge_enabled` read `OFF` before, Nova accepts the start, and it publishes `ON`

#### Scenario: Start with an unknown presence
- **WHEN** a car waits by `manual-start` under the boot lock, `vehicle_connected` publishes `None`, and Home Assistant sends a live `ON`
- **THEN** Nova accepts the start

#### Scenario: Retained start
- **WHEN** a retained `ON` arrives while a car waits by `manual-start`
- **THEN** it is dropped and the car still waits
