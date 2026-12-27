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
- **THEN** the UI says that the energy, load shedding and the over-current check use this value and to check it against a clamp meter, and shows the values read back

#### Scenario: Calibration fields
- **WHEN** the page opens and the controller reads a scale of 220 and an offset of 0 mA
- **THEN** the two fields are filled with 220 and 0

#### Scenario: Calibration unknown
- **WHEN** the calibration is null
- **THEN** the UI says that this controller does not give it, with no control

#### Scenario: Reset of the counters
- **WHEN** the installer resets the fault counters
- **THEN** the UI says that the controller's own energy total is erased too, and that Nova's total is kept, before asking for the confirmation

### Requirement: Safety checks in the web UI
The web UI SHALL offer an installer a switch for each safety check and the boot lock. Before turning one off, it SHALL ask to unplug the vehicle, say what is no longer protected, and ask for a confirmation. The text SHALL hold whether the check has failed or not. Before turning the boot lock on, it SHALL say that after a restart the charger waits for Nova before it charges.

#### Scenario: Ground check off
- **WHEN** the installer turns the ground check off
- **THEN** the UI says that the charger may charge without an earth connection, and sends nothing before the confirmation

#### Scenario: Stuck relay check off
- **WHEN** the installer turns the stuck relay check off
- **THEN** the UI says that, if the relay is stuck, the plug can be live now, even without a vehicle, and that nothing in the charger can cut it; it says to switch the circuit off at the breaker and have the relay checked, and sends nothing before the confirmation

#### Scenario: Self-test off
- **WHEN** the installer turns the GFCI self-test off
- **THEN** the UI says to do it only if the circuit has its own GFCI and to restart the controller before the next charge, and sends nothing before the confirmation

#### Scenario: Boot lock off
- **WHEN** the installer turns the boot lock off
- **THEN** the UI says that, after a restart, the charger may start a charge by itself, even in Off or paused, at its own maximum, until Nova takes over, and sends nothing before the confirmation

#### Scenario: Boot lock off refused at start
- **WHEN** the mode is not Off and turning the boot lock off is answered 409 `controller_state_unknown`
- **THEN** the UI says to choose Off first

#### Scenario: Check turned on
- **WHEN** the installer turns a check on
- **THEN** no confirmation is asked and the check shows on only after it was read back

### Requirement: The web UI asks for a restart of the controller
After the GFCI self-test was turned off, the web UI SHALL always ask to restart the controller before the next charge. After another check was turned off, it SHALL ask for it while the controller still reports a fault or a start that has not ended. The text SHALL come with a "Restart the controller" button where Nova offers that command outside the debug console, and otherwise SHALL say to switch the charger off and on at the breaker.

#### Scenario: Self-test turned off without a fault
- **WHEN** the self-test was turned off and reads off, and the controller reports state 0x01
- **THEN** the UI asks to restart the controller before the next charge

#### Scenario: Controller still blocked
- **WHEN** the ground check was turned off and the controller still reports state 0x07
- **THEN** the UI asks to restart the controller

#### Scenario: No restart command
- **WHEN** Nova offers no restart of the controller outside the debug console
- **THEN** the UI says to switch the charger off and on at the breaker, without a button
