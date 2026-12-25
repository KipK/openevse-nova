# Spec Delta

## MODIFIED Requirements

### Requirement: Payload formats of the state
Numbers SHALL be decimal integers in the unit that the topic name ends with, or for `vehicle_range` and `session_limit_range` in the unit chosen for the range, true or false values `ON` or `OFF`, and codes those of the HTTP API. `closed_gates` and `warnings` SHALL be codes separated by commas, or `none`, of at most 255 bytes; codes that do not fit SHALL be replaced by a final `more`.

#### Scenario: Two gates closed
- **WHEN** the mode is Off and the heartbeat is lost
- **THEN** `closed_gates` publishes `mode_off,heartbeat_unavailable`

#### Scenario: Every warning at once
- **WHEN** every warning is active
- **THEN** `warnings` is at most 255 bytes, holds whole codes only and ends with `more`

## ADDED Requirements

### Requirement: Topics of the vehicle
Nova SHALL publish `vehicle_soc_pct` and `session_limit_soc_pct` only while the state of charge topic is set, `vehicle_range` and `session_limit_range` only while the range topic is, `vehicle_charge_time_left_s` and `vehicle_charge_limit_pct` only while theirs is. A value not available SHALL be `None`, and a limit of another kind or none `0`. `session_limit_range` SHALL be `None` while a limit in the other unit is in force. `session_limit_kind` SHALL be `soc` or `range` for these limits.

#### Scenario: Limit at eighty percent
- **WHEN** a limit of 80 % is in force and the state of charge is 62.4 %
- **THEN** `session_limit_kind` is `soc`, `session_limit_soc_pct` 80, `vehicle_soc_pct` 62, `session_limit_wh` 0

#### Scenario: Car silent
- **WHEN** the state of charge has not arrived for 86401 s
- **THEN** `vehicle_soc_pct` publishes `None`

#### Scenario: Nothing set
- **WHEN** no vehicle topic is set
- **THEN** none of these topics is published
