## ADDED Requirements

### Requirement: Controller maximum current
An installer SHALL be able to set the maximum current that the controller keeps, from 6 A up to the lower of its hardware maximum and Nova's installer maximum. Outside, the request SHALL be refused with 422 `limit_out_of_range` and the bounds. After the write, the current applied SHALL again be at most the permitted current before any vehicle can charge on it.

#### Scenario: From 24 A to 32 A
- **WHEN** the controller maximum is 24000 mA, the installer maximum 32000 mA, and the installer sets 32000 mA
- **THEN** the controller reads 32 A, and the current applied is back to the permitted current at the end of the resync

#### Scenario: Above the installer maximum
- **WHEN** the installer maximum is 16000 mA and a request asks for 32000 mA
- **THEN** the response is 422 with the bounds 6000 and 16000 mA, and nothing is sent

#### Scenario: Not whole amperes
- **WHEN** a request asks for 16500 mA
- **THEN** the response is 422 `invalid_field` and nothing is sent

### Requirement: Hardware maximum is set once
An installer SHALL be able to set the hardware maximum of the controller, from 6 A to 80 A, only with an explicit confirmation. When the controller refuses because it was set before, the answer SHALL be 409 `command_refused` and the resource SHALL show the value in force.

#### Scenario: First time
- **WHEN** it was never set and the installer sets 32000 mA with a confirmation
- **THEN** the controller reads a hardware maximum of 32 A

#### Scenario: Without a confirmation
- **WHEN** the request has no confirmation
- **THEN** the response is 422 `confirmation_required` and nothing is sent

#### Scenario: Already set
- **WHEN** the hardware maximum was set before
- **THEN** the response is 409 `command_refused` and the value is unchanged

### Requirement: Service level
The resource SHALL report the service level, 1 or 2, and whether the controller detects it by itself. An installer SHALL be able to set 1 or 2, which ends the automatic detection. Nova SHALL NOT turn the automatic detection on. After the write, Nova SHALL send the grid voltage again and SHALL NOT take the change for a controller restart.

#### Scenario: Wrong detection corrected
- **WHEN** the controller detected level 1 and the installer sets level 2
- **THEN** the controller reads level 2 without automatic detection, and the grid voltage in force is sent again

### Requirement: Only the GFCI self-test can be turned off
An installer SHALL be able to turn the GFCI self-test on or off. For the diode, ventilation, ground, stuck relay, temperature and over-current checks and the boot lock, a request to turn one on SHALL be accepted, and a request to turn one off SHALL be refused with 422 `invalid_field` and send nothing. No path of Nova SHALL turn one of them off.

#### Scenario: GFCI self-test off
- **WHEN** the installer turns the GFCI self-test off
- **THEN** it reads off, no warning is raised, and the GFCI protection itself stays active in the controller

#### Scenario: Ground check restored
- **WHEN** the ground check was off and the installer turns it on
- **THEN** it reads on and the warning `safety_check_disabled` ends

#### Scenario: Boot lock restored
- **WHEN** the boot lock was off and the installer turns it on
- **THEN** it reads on, the warning `safety_check_disabled` ends, and after its next restart the controller waits for Nova before it allows a charge

#### Scenario: Ground check off
- **WHEN** a request asks to turn the ground check off
- **THEN** the response is 422 and nothing is sent

### Requirement: Current sensor calibration
The resource SHALL report the scale and the offset (mA) of the current sensor. An installer SHALL be able to set both together, with a scale between half and twice the one in force and an offset from -2000 to 2000 mA. Outside, the request SHALL be refused with 422 `invalid_field`.

#### Scenario: Small correction
- **WHEN** the scale is 220 and the installer sets 214 with an offset of 0 mA
- **THEN** the controller reads 214 and 0

#### Scenario: Typing error
- **WHEN** the scale is 220 and a request asks for 2140
- **THEN** the response is 422 and nothing is sent

### Requirement: Display backlight type
An installer SHALL be able to choose a colour or a monochrome backlight for the controller's display.

#### Scenario: Monochrome
- **WHEN** the installer chooses monochrome
- **THEN** the controller's settings read monochrome

### Requirement: Reset of the fault counters
An installer SHALL be able to reset the fault counters of the controller with an explicit confirmation, on controllers of generation 9 only. Nova's own energy meter SHALL NOT change. The answer SHALL be judged on the counters read again.

#### Scenario: Reset
- **WHEN** the counters read 0, 14 and 0 and the installer confirms the reset on a v9 controller
- **THEN** they read 0, 0 and 0, and the total energy shown by Nova is unchanged

#### Scenario: Version 8 controller
- **WHEN** the controller is of generation 8
- **THEN** the reset is reported as unavailable, a request is refused with 409 `command_refused`, and nothing is sent
