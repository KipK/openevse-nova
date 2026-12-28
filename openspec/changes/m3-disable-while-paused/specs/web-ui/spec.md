## ADDED Requirements

### Requirement: Wake option on the Vehicle page
The Vehicle page SHALL offer the option as one switch, with a text that says to use it only for a vehicle that does not start again after a pause, and to turn it off if the vehicle shows an error. It SHALL NOT depend on MQTT.

#### Scenario: Turned on
- **WHEN** the installer turns the switch on and saves
- **THEN** the page shows it on, and does not ask for a restart

#### Scenario: MQTT not set
- **WHEN** MQTT is not set
- **THEN** the switch can still be changed and saved

#### Scenario: During the switch-off
- **WHEN** the status is paused by Nova, resuming, and `vehicle_connected` is null
- **THEN** the Charge screen says that the charge resumes, not that the vehicle is unplugged
