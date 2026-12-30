# home-assistant-discovery Delta Specification

## MODIFIED Requirements

### Requirement: Entities of the vehicle
Nova SHALL announce `vehicle_soc`, `vehicle_range`, `vehicle_charge_time_left` and `vehicle_charge_limit` each only while its MQTT or HTTP source is set, `session_limit_soc` only while the state of charge source is, and `session_limit_range` only while the range source is. Their names SHALL be in English. With "accept commands" on, the two limits SHALL be numbers, 0 to 100 % by 1 and 0 to 1000 km or mi by 10, with 0 as "none"; with it off, sensors with the same key.

#### Scenario: State of charge only
- **WHEN** only the state of charge source is set
- **THEN** the device has `vehicle_soc` and `session_limit_soc`, and none of the four others

#### Scenario: Topic removed
- **WHEN** the installer removes the range source
- **THEN** within 30 s of the reconnection `vehicle_range` and `session_limit_range` are gone from Home Assistant

#### Scenario: Unit changed
- **WHEN** the installer changes the unit from km to miles
- **THEN** the same two entities announce `mi`

#### Scenario: Range shown in the other unit
- **WHEN** the unit is km, Home Assistant shows `session_limit_range` in miles, and the user sets it to 200
- **THEN** Nova receives a whole number of km and the limit is 321 or 322 km

#### Scenario: Car silent
- **WHEN** the state of charge is not available
- **THEN** `vehicle_soc` reads unknown, and the entity stays

#### Scenario: Limit set from a dashboard
- **WHEN** commands are accepted, the state of charge is available and the user sets `session_limit_soc` to 80
- **THEN** the session limit is 80 %

#### Scenario: The source changes
- **WHEN** Home Assistant discovery is enabled and SOC changes from an MQTT topic to HTTP
- **THEN** the SOC sensor and its session limit keep their unique IDs, show the normal unavailable or unset values until applicable and use the new source thereafter
