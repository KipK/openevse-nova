# Spec Delta

## ADDED Requirements

### Requirement: The installer chooses the phase count
The commissioning step and the installer limits page SHALL offer the phase count as a choice between single-phase and three-phase, with single-phase preselected at commissioning. The choice SHALL state the assumption that the vehicle uses every phase of the charger with a balanced load, and that current limits stay per phase. The nominal voltage field SHALL be labelled as the voltage per phase, line to neutral in three-phase.

#### Scenario: Commissioning step
- **WHEN** the installer maximum step of the setup is shown
- **THEN** single-phase is selected, three-phase can be chosen, and the request sent after confirmation carries the chosen `phases`

#### Scenario: Defaulted phase count
- **WHEN** the limits page reads `phases_defaulted` true
- **THEN** it asks the installer to confirm the phase count

#### Scenario: Installer changes the phase count
- **WHEN** the installer selects three-phase on the limits page and saves
- **THEN** the PUT carries `phases` 3 with the unchanged installer maximum

### Requirement: Power comes from Nova's meter
Every power figure SHALL show `measurements.power_w` from the state. The UI SHALL NOT compute power from the current and the voltage.

#### Scenario: Three-phase charge
- **WHEN** a state shows `measurements.power_w` 11040, fresh, with `current_ma` 16000 and `voltage_mv` 230000
- **THEN** the power reads about 11 kW, not 3.7 kW

### Requirement: The installer energy page offers reset and import
The Installer section SHALL show the meter total and offer a meter reset and an import of the controller total. The import SHALL show the controller total and the total it would set from the energy resource, SHALL send that controller total only after an explicit confirmation, and SHALL be unavailable while `import_allowed` is false or the controller total is null.

#### Scenario: Import offered
- **WHEN** the energy resource reports `controller_total_wh` 400000, `import_wh` 1200000 and `import_allowed` true
- **THEN** the page shows 400 kWh read from the controller and 1200 kWh as the new total, and sends nothing before the confirmation

#### Scenario: Import done
- **WHEN** the energy resource reports `import_allowed` false
- **THEN** the import is unavailable and the page says a meter reset allows an import

#### Scenario: Controller total changed
- **WHEN** an import answers 409 `controller_total_changed`
- **THEN** the page re-reads the energy resource and asks for confirmation again with the new values

## MODIFIED Requirements

### Requirement: Stale measurements are never shown as live
A measurement whose `stale` flag is true SHALL be shown greyed with its age and SHALL NOT enter any figure shown as live, such as the power. The UI SHALL NOT show "updated N s ago" text for live values.

#### Scenario: Stale current
- **WHEN** `measurements.current_ma.stale` and `measurements.power_w.stale` are true
- **THEN** the current and the power are greyed with their age and no power is shown as live

### Requirement: The binding constraint leads, the details list every cap
The banner SHALL show the binding constraint first and at most one item plus a count of others. The details view SHALL list every cap of `limits.caps` with its value, the closed gates, the chosen limit, the allowed maximum, the measured current, voltage and power, the session energy, the session charge time and vehicle presence, each measurement with its age when stale.

#### Scenario: Cable limit below the user limit
- **WHEN** `binding` is `cable` at 13000 mA and the user limit is 16000 mA
- **THEN** the banner names the cable and the details list cable 13 A and user 16 A

### Requirement: Session energy and charging time stay visible
The UI SHALL show `energy.session_wh` and `energy.session_charge_time_s` from the state, and keep showing them after a pause, a mode Off, a fault, a lost controller link and an unplug, until the next plug-in resets them.

#### Scenario: Fault after a session
- **WHEN** a fault occurs after 12.4 kWh were delivered
- **THEN** the session energy still shows 12.4 kWh

#### Scenario: After unplug
- **WHEN** the vehicle was unplugged after a 12.4 kWh session
- **THEN** the session energy still shows 12.4 kWh until the next plug-in

### Requirement: Durations use one format
Every duration SHALL be shown as `m:ss` below one hour and `h:mm:ss` from one hour, in every screen and language.

#### Scenario: Long session
- **WHEN** `energy.session_charge_time_s` is 6120
- **THEN** the charging time reads `1:42:00`

### Requirement: Status shows live and static diagnostics
The Status section SHALL show the controller link, clock, temperature, the total energy of Nova's meter (`energy.total_wh`) and warnings from the live state, and the Nova version and build, controller firmware, hostname, device id and network from the latest `info` message of the stream, with no request and no refresh control.

#### Scenario: Open Status
- **WHEN** the user opens Status
- **THEN** no request is made and the section shows the latest `info` message

#### Scenario: Network changes while Status is open
- **WHEN** an `info` message with another station RSSI arrives while Status is open
- **THEN** the section shows the new value without any user action

#### Scenario: Total energy
- **WHEN** a state shows `energy.total_wh` 1235000
- **THEN** Status shows 1235 kWh

### Requirement: First run sets up the unit over the access point
On an unclaimed unit the UI SHALL run setup in this order: create the PIN and log in, optionally change the access-point password, set the installer maximum and the phase count, choose the Wi-Fi network and join it live, then an end page. The end page SHALL show Nova's new station address and its `<hostname>.local` name from the moment the join succeeded, and SHALL send no restart until the user asks to open Nova on the network.

#### Scenario: Fresh unit
- **WHEN** a phone opens the UI of an unclaimed unit over its access point
- **THEN** the setup starts at PIN creation, and after a successful join the end page shows the station IPv4 address and `http://<hostname>.local` before any restart is sent

#### Scenario: Wrong Wi-Fi password during setup
- **WHEN** the join of the Wi-Fi step ends `failed` with reason `wrong_password`
- **THEN** the UI stays on the Wi-Fi step, says the password was refused, keeps the chosen network and asks for the password again

### Requirement: Destructive installer actions need a strong confirmation
Restart, factory reset, access-point password changes and the energy meter reset SHALL be sent only after an explicit confirmation. Factory reset SHALL also require the current PIN and a typed confirmation.

#### Scenario: Factory reset
- **WHEN** the installer starts a factory reset
- **THEN** nothing is sent until the PIN and the typed confirmation are given

#### Scenario: Meter reset
- **WHEN** the installer starts a meter reset
- **THEN** nothing is sent until the installer confirms that the total will be set to 0
