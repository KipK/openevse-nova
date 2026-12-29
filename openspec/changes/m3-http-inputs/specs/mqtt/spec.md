# mqtt Delta Specification

## MODIFIED Requirements

### Requirement: Topics of the vehicle
Nova SHALL publish `vehicle_soc_pct` and `session_limit_soc_pct` only while the state of charge source is set, `vehicle_range` and `session_limit_range` only while the range source is, `vehicle_charge_time_left_s` and `vehicle_charge_limit_pct` only while theirs is. A value not available SHALL be `None`, and a limit of another kind or none `0`. `session_limit_range` SHALL be `None` while a limit in the other unit is in force. `session_limit_kind` SHALL be `soc` or `range` for these limits.

#### Scenario: Limit at eighty percent
- **WHEN** a limit of 80 % is in force and the state of charge is 62.4 %
- **THEN** `session_limit_kind` is `soc`, `session_limit_soc_pct` 80, `vehicle_soc_pct` 62, `session_limit_wh` 0

#### Scenario: Car silent
- **WHEN** the state of charge has not arrived for 86401 s
- **THEN** `vehicle_soc_pct` publishes `None`

#### Scenario: Nothing set
- **WHEN** no vehicle source is set
- **THEN** none of these topics is published

#### Scenario: An HTTP value is published
- **WHEN** MQTT is connected, SOC uses HTTP and Nova accepts a report of 62 %
- **THEN** `vehicle_soc_pct` publishes 62 under the usual timing rules without a subscription for SOC

## ADDED Requirements

### Requirement: Only selected topics feed the shared readings
Nova SHALL subscribe for an input only if its source is MQTT. A late live or retained message from an earlier configuration SHALL NOT replace a reading, renew its age or count for recovery. HTTP acceptance SHALL NOT change MQTT packet counters. Broker disconnect or reconnect alone SHALL have no effect on HTTP inputs.

#### Scenario: Retained packet from the former source
- **WHEN** a queued retained power limit of 9000 W from the previous subscription arrives after switching to HTTP and accepting 4000 W
- **THEN** the limit remains 4000 W with its original receipt time

#### Scenario: No broker for one source
- **WHEN** the broker goes offline while HTTP grid power reports continue
- **THEN** Nova keeps processing the reports and only the silent inputs age out under their existing rules
