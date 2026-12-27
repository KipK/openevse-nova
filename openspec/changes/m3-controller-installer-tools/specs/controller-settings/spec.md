## ADDED Requirements

### Requirement: Controller maximum current
An installer SHALL be able to set the maximum current that the controller keeps, from 6 A up to the lower of the hardware maximum that `$GC` reports (24 A at level 1) and Nova's installer maximum. Outside, the request SHALL be refused with 422 `limit_out_of_range` and the bounds; without an installer maximum, with 409 `limits_not_set`; without a verified heartbeat, with 409 `controller_state_unknown`. The frame right after the write SHALL put the current back.

#### Scenario: From 24 A to 32 A
- **WHEN** the controller maximum is 24000 mA, the installer maximum 32000 mA, the permitted current 16000 mA, and the installer sets 32000 mA
- **THEN** the controller reads a maximum of 32 A and applies 16 A at the end of the resync

#### Scenario: Above the installer maximum
- **WHEN** the installer maximum is 16000 mA and a request asks for 32000 mA
- **THEN** the response is 422 with the bounds 6000 and 16000 mA, and nothing is sent

#### Scenario: Level 1
- **WHEN** the controller is at level 1, the installer maximum is 32000 mA and a request asks for 32000 mA
- **THEN** the response is 422 with the bounds 6000 and 24000 mA, and nothing is sent

#### Scenario: Before commissioning
- **WHEN** no installer maximum is set and a request asks for 16000 mA
- **THEN** the response is 409 `limits_not_set` and nothing is sent

#### Scenario: Heartbeat not verified
- **WHEN** the controller refused the heartbeat setting and a request asks for 16000 mA
- **THEN** the response is 409 `controller_state_unknown` and nothing is sent

#### Scenario: Installer maximum lowered meanwhile
- **WHEN** a request for 32000 mA was accepted and the installer maximum becomes 16000 mA before the link takes it
- **THEN** nothing is sent and the response is 422 with the bounds 6000 and 16000 mA

#### Scenario: Not whole amperes
- **WHEN** a request asks for 16500 mA
- **THEN** the response is 422 `invalid_field` and nothing is sent

### Requirement: Hardware maximum is offered only when it was never set
The hardware maximum SHALL be changeable only when the controller, at level 2, reads 80 A, the value of one never set, and the installer maximum is below 80 A. It SHALL then be accepted once, with a confirmation, from the installer maximum to 79 A; outside, 422 `limit_out_of_range`; without an installer maximum, 409 `limits_not_set`. When it is not changeable, a write SHALL be refused with 409 `command_refused` and send nothing. At level 1 its value SHALL be null.

#### Scenario: First time
- **WHEN** the controller reads 80 A at level 2, the installer maximum is 32000 mA and the installer sets 40000 mA with a confirmation
- **THEN** the controller reads a hardware maximum of 40 A, and it is no longer changeable

#### Scenario: Without a confirmation
- **WHEN** the request has no confirmation
- **THEN** the response is 422 `confirmation_required` and nothing is sent

#### Scenario: Below the installer maximum
- **WHEN** the installer maximum is 32000 mA and a request asks for 16000 mA
- **THEN** the response is 422 with the bounds 32000 and 79000 mA, and nothing is sent

#### Scenario: Before commissioning
- **WHEN** no installer maximum is set and a request asks for 40000 mA with a confirmation
- **THEN** the response is 409 `limits_not_set` and nothing is sent

#### Scenario: Another value read
- **WHEN** the controller reads 32 A at level 2
- **THEN** the value is 32000 mA and not changeable, and a write is refused with 409 `command_refused` and sends nothing

#### Scenario: Level 1
- **WHEN** the controller is at level 1
- **THEN** the value is null and not changeable

#### Scenario: Set to 80 A before
- **WHEN** the controller reads 80 A at level 2 and answers the write with `$NK`
- **THEN** the response is 409 `command_refused` and the value is unchanged

### Requirement: Service level
The resource SHALL report the service level, 1 or 2, and whether the controller detects it by itself. An installer SHALL be able to set 1 or 2, which ends the detection, only while the controller sleeps, as in Off, with its boot lock released and the heartbeat verified; otherwise 409 `controller_state_unknown`. Nova SHALL NOT turn the detection on. After the write, it SHALL send the grid voltage again and SHALL NOT take the change for a restart.

#### Scenario: Wrong detection corrected
- **WHEN** the charger is in Off, the controller detected level 1 and the installer sets level 2
- **THEN** the controller reads level 2 without automatic detection, and the grid voltage in force is sent again

#### Scenario: Right level, found by detection
- **WHEN** the charger is in Off, the controller detected level 2 by itself and the installer sets level 2
- **THEN** the write is sent and the controller reads level 2 without automatic detection

#### Scenario: Not in Off
- **WHEN** the controller is in state 0x01 and the installer sets level 2
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

### Requirement: Only the GFCI self-test can be turned off
An installer SHALL be able to turn the GFCI self-test on or off. For the diode, ventilation, ground, stuck relay, temperature and over-current checks and the boot lock, a request to turn one on SHALL be accepted, and a request to turn one off SHALL be refused with 422 `invalid_field` and send nothing. No path of Nova SHALL turn one of them off.

#### Scenario: GFCI self-test off
- **WHEN** the controller is ready, without a fault, and the installer turns the GFCI self-test off
- **THEN** it reads off without a confirmation, no warning is raised, and nothing else changes in the controller's settings

#### Scenario: Ground check restored
- **WHEN** the ground check was off and the installer turns it on
- **THEN** it reads on and the warning `safety_check_disabled` ends

#### Scenario: Boot lock restored
- **WHEN** the boot lock was off and the installer turns it on
- **THEN** it reads on, the warning `safety_check_disabled` ends, no controller restart is reported and the charger stays ready

#### Scenario: Controller restart with the boot lock restored
- **WHEN** the boot lock was turned on and the controller restarts
- **THEN** it allows no charge until Nova releases the lock, after the current and the grid voltage are set again

#### Scenario: Ground check off
- **WHEN** a request asks to turn the ground check off
- **THEN** the response is 422 and nothing is sent

### Requirement: Turning off a self-test that failed needs a confirmation
In fault state 0x09 the ground-fault protection may not work. A request that turns the GFCI self-test off in this state SHALL be refused with 422 `confirmation_required`, and send nothing, unless its member `confirm` names this setting.

#### Scenario: Without a confirmation
- **WHEN** the controller reports state 0x09 and a request turns the self-test off without `confirm`
- **THEN** the response is 422 `confirmation_required` and nothing is sent

#### Scenario: Failure seen after the request
- **WHEN** a request without `confirm` was accepted, and the state read for it is 0x09
- **THEN** nothing is written and the response is 409 `controller_state_unknown`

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

## MODIFIED Requirements

### Requirement: A setting can be turned off in the fault that it causes
A cable input shorted at start can show as 0x0F, as 0x00, or as 0xFE with the boot lock shown. Nova SHALL accept to turn the cable detection off in these three cases too, and the GFCI self-test off in 0x09, on a state read for the request without the vehicle flag. Every other write in these cases, and every write in another fault state, SHALL be refused with 409 `controller_state_unknown`.

#### Scenario: Cable input shorted at start
- **WHEN** the detection is on, the controller reports state 0x0F without a vehicle, and the installer turns the detection off with its confirmation
- **THEN** the write is sent once and the detection reads off

#### Scenario: The same, paused by Nova
- **WHEN** the detection is on, the controller reports state 0xFE with its boot lock and without a vehicle, and the installer turns the detection off with its confirmation
- **THEN** the write is sent once and the detection reads off

#### Scenario: Cable without a rating
- **WHEN** the controller reports fault state 0x10 and a request turns the detection off
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Self-test failed at start
- **WHEN** the controller reports state 0x09 without a vehicle and the installer turns the GFCI self-test off with its confirmation
- **THEN** the write is sent once and the self-test reads off

#### Scenario: Self-test failed with a vehicle
- **WHEN** the controller reports state 0x09 with its vehicle flag and a request turns the self-test off
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Turn on during a fault
- **WHEN** the controller reports state 0x0F and a request turns the detection on
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Another fault
- **WHEN** the controller reports fault state 0x07 and a request turns the detection off
- **THEN** the response is 409 `controller_state_unknown` and nothing is written
