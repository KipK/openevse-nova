## MODIFIED Requirements

### Requirement: The charge enabled state
Nova SHALL publish `charge_enabled`: `OFF` while only a resume, permission or leaving mode Off lets the car charge (mode Off, a user pause, an external stop, a reached session limit, RFID closed), `ON` otherwise, also while Nova waits by itself (closed gate, minimum off time, schedule, sun), and `None` while `status` is `unknown`. While `status` is `fault` or `disabled` there is no pause reason: a user pause or an external stop then reads `ON` until the status says it again.

#### Scenario: User pause reads off
- **WHEN** the user paused the charge, with or without a car connected, also while a gate is closed or the minimum off time runs
- **THEN** once the controller sleeps, `charge_enabled` publishes `OFF`

#### Scenario: Stopped by something else
- **WHEN** mode Off is set, the controller was stopped by something else, or the session limit is reached
- **THEN** `charge_enabled` publishes `OFF`

#### Scenario: Nova waits by itself
- **WHEN** nothing but a closed gate other than RFID, the minimum off time, the schedule or the sun keeps the car from charging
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
