## ADDED Requirements

### Requirement: The installer can turn the cable detection on or off
The Installer section SHALL show the cable detection as the controller reports it. Before turning it on, the page SHALL say that it is for a socket with a removable cable, and that a charger with an attached cable may refuse to charge. Before turning it off, it SHALL say that a cable rated below the charger's current is no longer protected, and ask for a confirmation. Where it cannot be changed, the page SHALL show its state without a control.

#### Scenario: Turn on
- **WHEN** the installer turns the detection on
- **THEN** the page shows it on only after the controller's value was read back

#### Scenario: Vehicle connected
- **WHEN** a vehicle is connected
- **THEN** the page asks to unplug it and sends nothing

#### Scenario: Refused by the controller
- **WHEN** the response is 409 `command_refused`
- **THEN** the page says that this controller firmware does not offer the setting and shows the value unchanged
