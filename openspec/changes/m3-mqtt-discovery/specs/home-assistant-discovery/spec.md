# Spec Delta

## Purpose

Defines how Nova appears in Home Assistant through MQTT discovery: one device, its entities and actions, the fixed identifiers a dashboard card relies on, and how entities are updated and removed.

## ADDED Requirements

### Requirement: Discovery is an option of the MQTT settings
Nova SHALL publish discovery messages only while MQTT is enabled and the installer option "Home Assistant" is on. The option SHALL be off by default and after an update from an image without it.

#### Scenario: Option off
- **WHEN** Nova connects with the option off and it was never on
- **THEN** nothing is published under `homeassistant/`

#### Scenario: Option turned on
- **WHEN** the installer turns the option on and Home Assistant uses the same broker
- **THEN** within 30 s Home Assistant shows one device for this charger, with its entities and their values

### Requirement: All entities belong to one device
Every entity SHALL carry the same device: an identifier built from the factory MAC address, the manufacturer `OpenEVSE`, the model `Nova`, the host name as its name, the firmware version, and a link to the web page of the charger. Every entity SHALL be unavailable while `<base>/availability` is `offline`.

#### Scenario: Two chargers
- **WHEN** two chargers with the option on use the same broker with different base topics
- **THEN** Home Assistant shows two devices and no entity is shared

#### Scenario: Charger without power
- **WHEN** the charger loses power
- **THEN** all its entities become unavailable within 60 s

#### Scenario: Card configuration
- **WHEN** a card lists the devices of the MQTT integration with manufacturer `OpenEVSE` and model `Nova`
- **THEN** each charger with the option on is in the list, and nothing else of Nova

### Requirement: Every entity has a fixed identifier
The unique id of an entity SHALL be `nova_<MAC, 12 lower-case hex digits>_<key>`. A key SHALL never change meaning, unit or name in a later version, and SHALL NOT depend on the host name, the base topic, the language or the entity's name. A released key that disappears SHALL NOT be used again.

#### Scenario: Renamed entity
- **WHEN** the user renames an entity in Home Assistant, or changes the charger's host name or base topic
- **THEN** its unique id is unchanged, and a card that looks it up by device and key still finds it

#### Scenario: Suggested entity id
- **WHEN** Home Assistant creates the energy sensor of the charger with MAC address `24:6f:28:a1:b2:c3`
- **THEN** its unique id is `nova_246f28a1b2c3_session_energy` and the suggested entity id is `sensor.nova_a1b2c3_session_energy`

### Requirement: Names are in English
Entity names SHALL be in English. States that are codes SHALL be the codes of the HTTP API, so that a client can translate them.

#### Scenario: French Home Assistant
- **WHEN** Home Assistant runs in French
- **THEN** the entity is named "Session energy" and the status reads `charging`

### Requirement: Entities of the charge
Nova SHALL always announce these keys: `status`, `charging`, `problem`, `vehicle_connected`, `pause_reason`, `resume_in`, `closed_gates`, `fault_code`, `controller_link`, `warnings`, `current`, `power`, `voltage`, `temperature`, `session_energy`, `session_charge_time`, `total_energy` and `wifi_signal`.

#### Scenario: Energy dashboard
- **WHEN** the user adds a device to the Energy dashboard of Home Assistant
- **THEN** `total_energy` can be chosen, and it never decreases except after an import or a reset of the meter

#### Scenario: Controller link lost
- **WHEN** the link to the controller goes down
- **THEN** `status` reads `unknown`, and `current` and `power` read unknown rather than their last value

### Requirement: Entities of the limits and modes
Nova SHALL always announce these keys: `charging_mode`, `current_limit`, `temporary_limit`, `temporary_limit_left`, `permitted_current`, `limited_by`, `installer_max_current`, `boost`, `boost_time`, `session_limit_kind`, `session_limit_energy`, `session_limit_energy_used`, `session_limit_time`, `session_limit_time_used` and `session_limit_reached`.

#### Scenario: Session limit in progress
- **WHEN** a session limit of 10000 Wh has 4000 Wh counted
- **THEN** the kind reads `energy`, the limit 10 kWh, the energy used 4 kWh, and the time limit 0

#### Scenario: What limits the current
- **WHEN** a 20 A cable limits a charge whose chosen limit is 32 A
- **THEN** `current_limit` reads 32 A, `permitted_current` 20 A and `limited_by` `cable`

### Requirement: Entities of the options
Nova SHALL announce `solar_state`, `solar_reason`, `solar_current`, `solar_power` and `battery_power` only while solar charging is on; `shedding_state`, `shedding_reason`, `shedding_current` and `shedding_power_limit` only while load shedding is on; `grid_power` while either is on; and `schedule_in_slot`, `schedule_goal_reached` and `schedule_next_change` only while the schedule is on.

#### Scenario: Solar charging off
- **WHEN** solar charging, load shedding and the schedule are off
- **THEN** none of these entities exists in Home Assistant

#### Scenario: Schedule turned on
- **WHEN** the user turns the schedule on while Nova is connected
- **THEN** its three entities appear within 30 s

### Requirement: Settings can be changed from Home Assistant when commands are accepted
With "accept commands" on, `charging_mode` SHALL be a select, and `current_limit`, `boost_time`, `session_limit_energy` and `session_limit_time` SHALL be numbers with the bounds of their command and 0 as "none" for the last three. With it off, or for `current_limit` before commissioning, they SHALL be sensors with the same key.

#### Scenario: Current limit slider
- **WHEN** the installer maximum is 16 A and commands are accepted
- **THEN** `current_limit` is a number from 6 to 16 A in steps of 1 A, and setting it to 10 sets the permanent limit to 10000 mA

#### Scenario: Choice of modes
- **WHEN** solar charging is on, the schedule is off and commands are accepted
- **THEN** `charging_mode` offers `normal`, `off` and `solar`

#### Scenario: Commands turned off
- **WHEN** the installer turns "accept commands" off
- **THEN** within 30 s of the reconnection the select and the numbers are gone, and sensors with the same keys show the values

### Requirement: Actions and refusals are entities
With "accept commands" on, Nova SHALL announce the buttons `pause`, `resume`, `boost_until_unplugged`, `stop_boost` and `clear_session_limit`, and the event `command_refused`. With it off it SHALL announce none of them. Every command but the temporary limit SHALL be usable through an entity of the device.

#### Scenario: Pause from a dashboard
- **WHEN** a charge runs, commands are accepted and the user presses `pause` in Home Assistant
- **THEN** the charge pauses as after a pause on the web page

#### Scenario: Refused action
- **WHEN** the user presses `resume` 10 s after a pause
- **THEN** the event `command_refused` fires with the command, the reason `too_soon` and the time to wait

### Requirement: Announcements follow the settings
Nova SHALL publish all announcements after each connection, each time Home Assistant announces that it started, and when the installer maximum or the set of options changes, but no more than one pass per 10000 ms. Announcements SHALL be retained. The values SHALL be published again after each pass.

#### Scenario: Home Assistant restarted
- **WHEN** Home Assistant restarts while Nova stays connected
- **THEN** within 30 s of its start message every announced entity has its value

#### Scenario: Charger off during a restart of Home Assistant
- **WHEN** Home Assistant restarts while the charger has no power
- **THEN** the device and its entities exist and are unavailable

#### Scenario: Installer maximum changed
- **WHEN** the installer maximum goes from 32 A to 16 A
- **THEN** within 30 s the maximum of `current_limit` is 16 A

#### Scenario: Old start message
- **WHEN** the broker holds a retained `online` on `homeassistant/status` at the subscription
- **THEN** it starts no pass of its own

### Requirement: Entities that no longer apply are removed
In each pass Nova SHALL remove from the broker the announcement of every entity that does not apply. When the option "Home Assistant" is turned off while MQTT stays enabled, Nova SHALL remove every announcement after the next connection.

#### Scenario: Option turned off
- **WHEN** the installer turns "Home Assistant" off, MQTT stays enabled and Nova reconnects
- **THEN** within 30 s the device and its entities are gone from Home Assistant, and no message of Nova is retained under `homeassistant/`

#### Scenario: MQTT turned off
- **WHEN** the installer disables MQTT with "Home Assistant" on
- **THEN** the entities stay in Home Assistant, unavailable

### Requirement: Announcing never delays measurements or control
While announcements are published, Nova SHALL keep reading measurement messages and SHALL NOT delay a control frame. It SHALL subscribe to the measurement topics before it publishes the first announcement.

#### Scenario: Reconnection with load shedding on
- **WHEN** the session is lost and comes back with load shedding on, the option on, and meter values every second
- **THEN** a meter value is read within 3000 ms of the reconnection, and the worst gap between two RAPI frames stays below 2000 ms
