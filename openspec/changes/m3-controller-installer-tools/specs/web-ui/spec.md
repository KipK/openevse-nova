## ADDED Requirements

### Requirement: Controller page
The Installer section SHALL offer a "Controller" page with the settings of the controller, each saved by itself and shown as read back. A setting that this controller lacks SHALL say so and offer no control. While a vehicle is connected, the page SHALL show the values and ask to unplug it.

#### Scenario: Maximum below the installer maximum
- **WHEN** the controller maximum is 24 A and the installer maximum 32 A
- **THEN** the page says that the controller limits the charge to 24 A

#### Scenario: Hardware maximum
- **WHEN** the installer enters a hardware maximum
- **THEN** the page says that it can never be changed again, before asking for the confirmation

#### Scenario: Reset of the counters
- **WHEN** the installer resets the fault counters
- **THEN** the page says that the controller's own energy total is erased too, and that Nova's total is kept, before asking for the confirmation

### Requirement: Safety checks on the Controller page
The page SHALL offer a switch for the GFCI self-test, with the text that it may be turned off if the circuit is already protected by a GFCI. For each other check it SHALL offer only "Turn on", and only while the check is off.

#### Scenario: Everything on
- **WHEN** every check is on
- **THEN** the only control among the checks is the GFCI self-test switch

#### Scenario: Diode check found off
- **WHEN** the diode check is off
- **THEN** the page offers to turn it on
