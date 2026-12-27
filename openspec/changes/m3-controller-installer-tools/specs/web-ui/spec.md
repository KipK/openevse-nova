## ADDED Requirements

### Requirement: Controller settings in the web UI
The web UI SHALL show an installer the settings of the controller, each saved by itself and shown as read back. A setting that this controller lacks SHALL say so and have no control. While a vehicle is connected, the UI SHALL show the values and ask to unplug it. It SHALL ask for a confirmation where the API needs one, and send nothing before it.

#### Scenario: Maximum below the installer maximum
- **WHEN** the controller maximum is 24 A and the installer maximum 32 A
- **THEN** the UI says that the controller limits the charge to 24 A

#### Scenario: Maximum above the installer maximum
- **WHEN** the controller maximum is 32 A and the installer maximum 16 A
- **THEN** the UI says that the controller may use up to 32 A after a restart, until Nova sets the current

#### Scenario: Hardware maximum never set
- **WHEN** the hardware maximum is changeable
- **THEN** the UI asks for the rating of the charger's hardware, not of the circuit, and says that it can never be changed again, before asking for the confirmation

#### Scenario: Hardware maximum not changeable
- **WHEN** the hardware maximum is not changeable
- **THEN** the UI shows its value, or that it is unknown, without a control, and does not say that it was set

#### Scenario: Service level outside Off
- **WHEN** the mode is not Off
- **THEN** the UI says to choose Off before changing the service level, and offers no control for it

#### Scenario: Level that brings a higher maximum
- **WHEN** the mode is Off and, after a level change, the controller maximum is 40 A and the installer maximum 32 A
- **THEN** the UI says to lower the controller maximum before leaving Off

#### Scenario: Calibration
- **WHEN** the installer changes the calibration
- **THEN** the UI says that the energy and the over-current check of the charger use it, and shows the values read back

#### Scenario: Calibration unknown
- **WHEN** the calibration is null
- **THEN** the UI says that this controller does not give it, with no control

#### Scenario: Reset of the counters
- **WHEN** the installer resets the fault counters
- **THEN** the UI says that the controller's own energy total is erased too, and that Nova's total is kept, before asking for the confirmation

### Requirement: Safety checks in the web UI
The web UI SHALL offer an installer a switch for each safety check and the boot lock. Before turning one off, it SHALL ask to unplug the vehicle, say in one sentence what is no longer protected, and ask for a confirmation. For the GFCI self-test, this sentence SHALL be to turn it off only if the circuit has its own GFCI, whether the test has failed or not. Before turning the boot lock on, it SHALL say that after a restart the charger waits for Nova before it charges.

#### Scenario: Ground check off
- **WHEN** the installer turns the ground check off
- **THEN** the UI says that the charger may charge without an earth connection, and sends nothing before the confirmation

#### Scenario: Stuck relay check off
- **WHEN** the installer turns the stuck relay check off
- **THEN** the UI says that the plug may stay live after a charge with nothing to report it, and sends nothing before the confirmation

#### Scenario: Self-test off after a failure
- **WHEN** the self-test failed at start, the controller reads 0xFE, and the installer turns the test off
- **THEN** the UI says to turn it off only if the circuit has its own GFCI, and sends nothing before the confirmation

#### Scenario: Controller still blocked
- **WHEN** a check was turned off and the controller still reports a fault or a start that has not ended
- **THEN** the UI says to restart the controller

#### Scenario: Check turned on
- **WHEN** the installer turns a check on
- **THEN** no confirmation is asked and the check shows on only after it was read back
