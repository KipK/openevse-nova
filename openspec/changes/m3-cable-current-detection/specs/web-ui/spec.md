## ADDED Requirements

### Requirement: The installer can turn the cable detection on or off
The Installer page SHALL have a "Controller" section with the cable detection as the controller reports it. Before turning it on, it SHALL say that it is for a socket with a removable cable, and that a charger with an attached cable may refuse to charge. Before turning it off, it SHALL ask to unplug the vehicle, say that a cable rated below the charger's current is no longer protected, and ask for a confirmation. Where it cannot be changed, it SHALL show its state without a control.

#### Scenario: Turn on
- **WHEN** the installer turns the detection on
- **THEN** the page shows it on only after the controller's value was read back

#### Scenario: Vehicle connected
- **WHEN** a vehicle is connected
- **THEN** the page asks to unplug it and sends nothing

#### Scenario: Refused by the controller
- **WHEN** the response is 409 `command_refused`
- **THEN** the page says that the controller refused the change and shows the value unchanged

#### Scenario: Outcome unknown
- **WHEN** the response is 504 `outcome_unknown`
- **THEN** the page says that the change is not confirmed, reads the resource again and shows the value it holds

#### Scenario: Not changeable
- **WHEN** the resource reports the detection as not changeable
- **THEN** the page says that this controller does not offer the setting, with no control

#### Scenario: State unknown in Off
- **WHEN** the mode is Off and the response is 409 `controller_state_unknown`
- **THEN** the page says to leave Off, wait until the charger is ready and try again

#### Scenario: Turn off
- **WHEN** the installer turns the detection off
- **THEN** the page asks to unplug the vehicle and gives the consequence, and sends nothing before the confirmation
