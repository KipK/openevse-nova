# Spec Delta

## ADDED Requirements

### Requirement: The installer configures MQTT
The MQTT section SHALL offer the installer the MQTT settings, and SHALL ask for the PIN like the other installer pages without an installer session. The password field SHALL never be filled from the device: it SHALL show only whether a password is set, and SHALL send a password only when the installer typed one or chose to clear it.

#### Scenario: Password left untouched
- **WHEN** the installer changes the host and saves without touching the password field
- **THEN** the PUT carries no `password` field

#### Scenario: Retained option saved
- **WHEN** the installer ticks "Use retained values" and saves
- **THEN** the PUT carries `use_retained` true

#### Scenario: Retained option kept
- **WHEN** "use retained values" is stored on and the installer changes the host and saves without touching the checkbox
- **THEN** the PUT carries `use_retained` true

#### Scenario: Refused by validation
- **WHEN** a PUT is answered 422 naming the L1 topic
- **THEN** the L1 field is marked with the reason and the other fields keep their input

### Requirement: The MQTT section shows the connection
The MQTT section SHALL show the connection status, including the latest reading of each measurement topic with its age or its error, and a marker on a retained reading. It SHALL read the status when the section opens and refresh it while the section stays visible, at most every 5 s.

#### Scenario: Reading with an error
- **WHEN** the status holds the error `not_a_number` for grid power
- **THEN** the page shows that the grid power topic receives a value that is not a number

#### Scenario: Retained reading
- **WHEN** the status holds a grid power reading with `retained` true
- **THEN** the page shows the value with a marker saying it is a retained value whose measurement age is unknown

## MODIFIED Requirements

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL offer the sections Wi-Fi, Status, Installer, MQTT and Developer, plus Home Assistant, Load shedding and Solar as placeholders, and the History tab as a placeholder. A placeholder SHALL show only that it is planned, with no control and no sample data.

#### Scenario: Open a planned section
- **WHEN** the user opens Solar
- **THEN** the page says it is planned for a later version and offers no control

#### Scenario: Open MQTT
- **WHEN** the installer opens MQTT
- **THEN** the page offers the MQTT settings and the connection status, not a placeholder
