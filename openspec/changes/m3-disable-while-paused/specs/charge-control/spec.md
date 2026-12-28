## MODIFIED Requirements

### Requirement: Charge status comes from fresh observations
Nova SHALL report a charge status (unknown, disconnected, connected, charging, paused by Nova with its cause: mode Off, user pause, gate, minimum off time or resuming; paused externally; disabled; fault) from the latest controller observations. It SHALL be unknown before the first completed resync, while the link is down, or when the state reading is too old, and paused in state 0xFF from `vehicle-wake`. Each measured value SHALL carry its observation time and a stale flag.

#### Scenario: Nova restart while charging
- **WHEN** Nova starts while the controller charges in state 0x03
- **THEN** the status is "unknown" until the resync completes, then "charging", and no `$FS` is sent

#### Scenario: Link down hides the status
- **WHEN** the link goes down at t = 100000 ms while charging at 15800 mA measured
- **THEN** the status is "unknown" and the measured current is reported as 15800 mA observed at most at t = 100000 ms, marked stale

#### Scenario: Requested, effective and measured current
- **WHEN** the user limit is 16000 mA, the cable cap 20000 mA, the installer maximum 32000 mA, and `$GG` reports 15800 mA
- **THEN** the state reports user limit 16000 mA, permitted current 16000 mA with binding source "user", requested run at 16 A, and measured current 15800 mA

#### Scenario: Disabled controller
- **WHEN** the controller reports state 0xFF, not from a `$FD` of `vehicle-wake`
- **THEN** the status is "disabled" and neither `$FS` nor `$FE` is sent

#### Scenario: Disabled by Nova before a restart
- **WHEN** Nova resumes with the wake option on and the controller reports state 0xFF after its `$FD`
- **THEN** the status is "paused by Nova (resuming)"
