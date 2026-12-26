# Spec Delta

## MODIFIED Requirements

### Requirement: Every entity has a fixed identifier
The unique id of an entity SHALL be `nova_<MAC, 12 lower-case hex digits>_<key>`. A key SHALL have one meaning and one unit, whether its entity can be written or not, and SHALL never change them in a later version; `vehicle_range` and `session_limit_range` have the unit chosen for the range, km or mi, given in their announcement. It SHALL NOT depend on the host name, the base topic, the language or the entity's name. A released key that disappears SHALL NOT be used again.

#### Scenario: Renamed entity
- **WHEN** the user renames an entity in Home Assistant, or changes the charger's host name or base topic
- **THEN** its unique id is unchanged, and a card that looks it up by device and key still finds it

#### Scenario: Suggested entity id
- **WHEN** Home Assistant creates the energy sensor of the charger with MAC address `24:6f:28:a1:b2:c3`
- **THEN** its unique id is `nova_246f28a1b2c3_session_energy` and the suggested entity id is `sensor.nova_a1b2c3_session_energy`

## ADDED Requirements

### Requirement: Entities of the vehicle
Nova SHALL announce `vehicle_soc`, `vehicle_range`, `vehicle_charge_time_left` and `vehicle_charge_limit` each only while its topic is set, `session_limit_soc` only while the state of charge topic is, and `session_limit_range` only while the range topic is. Their names SHALL be in English. With "accept commands" on, the two limits SHALL be numbers, 0 to 100 % by 1 and 0 to 1000 km or mi by 10, with 0 as "none"; with it off, sensors with the same key.

#### Scenario: State of charge only
- **WHEN** only the state of charge topic is set
- **THEN** the device has `vehicle_soc` and `session_limit_soc`, and none of the four others

#### Scenario: Topic removed
- **WHEN** the installer empties the range topic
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
