## ADDED Requirements

### Requirement: Controller settings in the web UI
The web UI SHALL show an installer the settings of the controller, each saved by itself and shown as read back. A setting that this controller lacks SHALL say so and have no control. While a vehicle is connected, the UI SHALL show the values and ask to unplug it. With a stuck relay it SHALL name the breaker instead. It SHALL ask for a confirmation where the API needs one, and send nothing before it.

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

#### Scenario: Vehicle connected with a stuck relay
- **WHEN** a vehicle is connected and the controller reports 0x08
- **THEN** the UI says to switch the circuit off at the breaker and have the relay checked, and does not ask to unplug: the plug can be live

### Requirement: Safety checks in the web UI
The web UI SHALL offer an installer a switch for each safety check and the boot lock. Before turning one off, it SHALL ask to unplug the vehicle, except for the stuck relay check, whose text starts from the breaker, say what is no longer protected, and ask for a confirmation. The text SHALL hold whether the check has failed or not. Before turning the boot lock on, it SHALL say that after a restart the charger waits for Nova before it charges.

#### Scenario: Ground check off
- **WHEN** the installer turns the ground check off
- **THEN** the UI says that the charger may charge without an earth connection, and sends nothing before the confirmation

#### Scenario: Stuck relay check off
- **WHEN** the installer turns the stuck relay check off
- **THEN** the UI says that, if the relay is stuck, the plug can be live now, even without a vehicle, and that nothing in the charger can cut it; it says to switch the circuit off at the breaker and have the relay checked, and sends nothing before the confirmation

#### Scenario: Temperature or over-current check off
- **WHEN** the installer turns the temperature check or the over-current check off
- **THEN** the UI says that, on some controllers, the other one goes off and on with it, and sends nothing before the confirmation

#### Scenario: Over-current check on while the temperature check is off
- **WHEN** both read off and turning the over-current check on is answered 409 `command_refused`
- **THEN** the UI says to turn the temperature check on first

#### Scenario: Self-test off
- **WHEN** the installer turns the GFCI self-test off
- **THEN** the UI says to do it only if the circuit has its own GFCI and to restart the controller before the next charge, and sends nothing before the confirmation

#### Scenario: Boot lock off
- **WHEN** the installer turns the boot lock off
- **THEN** the UI says that, after a restart, the charger may start a charge by itself, even in Off or paused, at its own maximum, until Nova takes over, and sends nothing before the confirmation

#### Scenario: Boot lock off refused at start
- **WHEN** the mode is not Off and turning the boot lock off is answered 409 `controller_state_unknown`
- **THEN** the UI says to choose Off first

#### Scenario: Refused although in Off
- **WHEN** the mode is Off and setting the service level or turning the boot lock off is answered 409 `controller_state_unknown`
- **THEN** the UI says to clear the timer set on the charger's own display, if there is one, and to try again

#### Scenario: Temperature check off during an overheating
- **WHEN** the controller reports 0x0A and turning the temperature check off is answered 409 `controller_state_unknown`
- **THEN** the UI says to choose Off, to switch the charger off and on at the breaker, and to try again

#### Scenario: Check turned on
- **WHEN** the installer turns a check on
- **THEN** no confirmation is asked and the check shows on only after it was read back

### Requirement: The web UI asks for a restart of the controller
After the GFCI self-test was turned off, the web UI SHALL always ask to restart the controller before the next charge. After another check was turned off, it SHALL ask for it while the controller still reports a fault or a start that has not ended. The text SHALL lead to "Restart the controller" on the Firmware page. After the stuck relay check was turned off in state 0x08, it SHALL offer no restart, and say only to switch the circuit off at the breaker and to have the relay checked.

#### Scenario: Self-test turned off without a fault
- **WHEN** the self-test was turned off and reads off, and the controller reports state 0x01
- **THEN** the UI asks to restart the controller before the next charge

#### Scenario: Controller still blocked
- **WHEN** the ground check was turned off and the controller still reports state 0x07
- **THEN** the UI asks to restart the controller

#### Scenario: Stuck relay check turned off
- **WHEN** the stuck relay check was turned off and the controller still reports state 0x08
- **THEN** the UI says to switch the circuit off at the breaker and to have the relay checked, with no restart button and no link to one

### Requirement: The restart confirmation says that a stopped charge can resume
Unless the boot lock reads on, the confirmation of the controller restart SHALL say that a charge stopped at the charger's button can start again.

#### Scenario: Charge stopped at the button
- **WHEN** the boot lock is off, or the controller has none, and a user asks for the restart
- **THEN** the confirmation says that a charge stopped at the charger's button can start again

### Requirement: The controller restart is confirmed and followed
The Firmware page SHALL offer the restart of the controller. The UI SHALL send it only after a confirmation, show it in progress for up to 25 s, and say each refusal in plain words: unplug the vehicle, stop the charge, wait, or, for a stuck relay, switch the circuit off at the breaker and have the relay checked. When the link or the state does not allow it, it SHALL say to switch the charger off and on at the breaker. An unknown outcome SHALL be said as such, and never sent again on its own.

#### Scenario: Refused during a charge
- **WHEN** the restart answers 409 `charge_in_progress`
- **THEN** the UI says to pause the charge first

#### Scenario: Refused with a vehicle
- **WHEN** the restart answers 409 `vehicle_connected`
- **THEN** the UI says to unplug the vehicle first

#### Scenario: Stuck relay
- **WHEN** the restart answers 409 `stuck_relay`
- **THEN** the UI says to switch the circuit off at the breaker and to have the relay checked

#### Scenario: Stuck relay with a vehicle
- **WHEN** the controller reports 0x08 and the restart answers 409 `vehicle_connected`, `link_not_ready` or `controller_state_unknown`
- **THEN** the UI says to switch the circuit off at the breaker and to have the relay checked, and does not ask to unplug or to switch the charger back on

#### Scenario: Overheating without a vehicle
- **WHEN** the controller reports 0x0A and the restart answers 409 `link_not_ready` or `controller_state_unknown`
- **THEN** the UI says to switch the charger off and on at the breaker

#### Scenario: Open Firmware page
- **WHEN** Firmware is open and a user without a session confirms the restart
- **THEN** it is sent and no password is asked

#### Scenario: Fault after the restart
- **WHEN** the restart answers 200 and the controller reports a failed start
- **THEN** the UI says that it restarted, and shows the fault

### Requirement: Each controller setting is on the page of its subject
The web UI SHALL show the controller's maximum current, its hardware maximum and the service level on Electrical installation, the safety checks and the fault counters on Safety, the calibration on Energy counter, and the display type on Firmware. Safety SHALL be listed in Settings.

#### Scenario: Energy counter open
- **WHEN** Energy counter is open and a user without a session opens it
- **THEN** the calibration is shown and can be changed, and no password is asked

#### Scenario: Safety
- **WHEN** a user without a session opens Safety
- **THEN** the login is shown

### Requirement: Opening Energy counter says what it allows
While the switch of Energy counter is off, Access SHALL say that the current calibration can then be changed too, and that wrong values can stop load shedding and the overcurrent check from protecting the installation.

#### Scenario: Energy counter switched off
- **WHEN** the installer turns the switch of Energy counter off
- **THEN** its sentence is shown before the save, and nothing is sent
