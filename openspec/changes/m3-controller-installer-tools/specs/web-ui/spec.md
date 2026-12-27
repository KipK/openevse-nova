## ADDED Requirements

### Requirement: Controller page
The Installer section SHALL offer a "Controller" page with the settings of the controller, each saved by itself and shown as read back. A setting that this controller lacks SHALL say so and offer no control. While a vehicle is connected, the page SHALL show the values and ask to unplug it.

#### Scenario: Maximum below the installer maximum
- **WHEN** the controller maximum is 24 A and the installer maximum 32 A
- **THEN** the page says that the controller limits the charge to 24 A

#### Scenario: Maximum above the installer maximum
- **WHEN** the controller maximum is 32 A and the installer maximum 16 A
- **THEN** the page says that the controller may use up to 32 A after a restart, until Nova sets the current

#### Scenario: Hardware maximum never set
- **WHEN** the hardware maximum is changeable
- **THEN** the page asks for the rating of the charger's hardware, not of the circuit, and says that it can never be changed again, before asking for the confirmation

#### Scenario: Hardware maximum not changeable
- **WHEN** the hardware maximum is not changeable
- **THEN** the page shows its value, or that it is unknown, without a control, and does not say that it was set

#### Scenario: Service level outside Off
- **WHEN** the mode is not Off
- **THEN** the page says to choose Off before changing the service level, and offers no control for it

#### Scenario: Level that brings a higher maximum
- **WHEN** the mode is Off and, after a level change, the controller maximum is 40 A and the installer maximum 32 A
- **THEN** the page says to lower the controller maximum before leaving Off

#### Scenario: Reset of the counters
- **WHEN** the installer resets the fault counters
- **THEN** the page says that the controller's own energy total is erased too, and that Nova's total is kept, before asking for the confirmation

### Requirement: A failed self-test on the Controller page
While the controller reports state 0x09, the page SHALL say that the ground-fault protection failed its test and may not work, and to turn the self-test off only if the circuit has its own GFCI. It SHALL ask for a confirmation before turning it off, then say that the controller must be restarted.

#### Scenario: Test failed
- **WHEN** the controller reports state 0x09 and the installer turns the self-test off
- **THEN** the page gives this text and sends nothing before the confirmation

### Requirement: Safety checks on the Controller page
The page SHALL offer a switch for the GFCI self-test, with the text that it may be turned off if the circuit is already protected by a GFCI. For each other check, boot lock included, it SHALL offer only "Turn on", and only while the check is off, with the text that Nova cannot turn it off again. For the boot lock it SHALL also say, before turning it on, that after a restart the charger waits for Nova before it charges.

#### Scenario: Everything on
- **WHEN** every check is on
- **THEN** the only control among the checks is the GFCI self-test switch

#### Scenario: Diode check found off
- **WHEN** the diode check is off
- **THEN** the page offers to turn it on and says that Nova cannot turn it off again

#### Scenario: Boot lock found off
- **WHEN** the boot lock is off
- **THEN** the page offers to turn it on and says that, after a restart, the charger waits for Nova before it charges
