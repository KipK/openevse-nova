# controller-settings Specification

## Purpose

Defines how an installer reads and changes the settings that the controller keeps in its own memory, so that each write is authorized, sent once, made without a vehicle and confirmed by reading the controller again.

## Requirements

### Requirement: Installer resource for controller settings
`GET /api/v1/installer/controller` SHALL return each controller setting that Nova knows, with its value, null until read, and whether it can be changed on this controller. `PUT` SHALL take exactly one setting and answer 200 with the whole resource as read back. The calibration and the display type SHALL instead be on `installer/controller/calibration` and `installer/controller/display`, by the same rules. Nova SHALL NOT store a copy, and a factory reset of Nova SHALL NOT change the controller.

#### Scenario: Turn the detection on
- **WHEN** an installer puts `cable_detection` true on a v9 controller without a vehicle
- **THEN** the response is 200 with `cable_detection` true, as read from the controller

#### Scenario: Without a session
- **WHEN** a client without an installer session sends the same request
- **THEN** the response is 401 and nothing is sent to the controller

#### Scenario: Two settings at once
- **WHEN** a request holds two settings, or none
- **THEN** the response is 422 and nothing is sent to the controller

#### Scenario: Setting of another resource
- **WHEN** an installer puts the calibration to `installer/controller`, or a safety check to `installer/controller/calibration`
- **THEN** the response is 400 `invalid_body` and nothing is sent to the controller

### Requirement: A controller setting is written only without a vehicle
Before a write, Nova SHALL read the controller state again. It SHALL write only if the last reading, checked right before the frame is sent, is state 0x01 or 0xFE without the vehicle flag and with the boot lock released. Otherwise it SHALL answer 409: `vehicle_connected` with a vehicle, `controller_state_unknown` when the link is not synced, the state is not read, or it does not tell.

#### Scenario: Vehicle connected
- **WHEN** the installer changes a setting while a vehicle is connected
- **THEN** the response is 409 `vehicle_connected` and nothing is written

#### Scenario: Charger paused by Nova
- **WHEN** the controller sleeps without a vehicle, its boot lock released, and the installer changes a setting
- **THEN** the setting is written

#### Scenario: Controller restarted in Off
- **WHEN** the controller sleeps with its boot lock shown and the installer turns the detection on
- **THEN** nothing is written and the response is 409 `controller_state_unknown`

#### Scenario: Only an older reading
- **WHEN** the last state reading shows no vehicle, and the state read for the request is not answered
- **THEN** nothing is written and the response is 409 `controller_state_unknown`

#### Scenario: Plugged in between the request and the frame
- **WHEN** the vehicle is plugged in after the request was accepted and before the frame left
- **THEN** the frame is not sent and the response is 409 `vehicle_connected`

#### Scenario: Link down
- **WHEN** the link to the controller is down
- **THEN** the response is 409 `controller_state_unknown` and nothing is sent

#### Scenario: Controller restarted, a minute later
- **WHEN** the controller, then Nova were restarted without a vehicle, and the installer changes the controller maximum a minute later
- **THEN** the setting is written

### Requirement: A setting can be turned off in the fault that it causes
On a state read for the request without the vehicle flag, Nova SHALL also accept to turn off: the cable detection in 0x0F, the GFCI self-test in 0x09, the ground check in 0x07, the temperature check in 0x0A, each of these four also in 0x00 or in 0xFE with the boot lock shown; the stuck relay check in 0x08 only; the boot lock in 0xFE with the lock shown and the controller's own delay timer not set.

#### Scenario: Cable input shorted at start
- **WHEN** the detection is on, the controller reports state 0x0F without a vehicle, and the installer turns the detection off with its confirmation
- **THEN** the write is sent once and the detection reads off

#### Scenario: The same, paused by Nova
- **WHEN** the detection is on, the controller reports state 0xFE with its boot lock and without a vehicle, and the installer turns the detection off with its confirmation
- **THEN** the write is sent once and the detection reads off

#### Scenario: Self-test failed at start
- **WHEN** the controller reports state 0x09 without a vehicle and the installer turns the GFCI self-test off with its confirmation
- **THEN** the write is sent once and the self-test reads off

#### Scenario: Self-test failed, then a pause and a resume
- **WHEN** the self-test failed at start, the controller reads 0x00 after `$FS` then `$FE`, and the installer turns the self-test off with its confirmation
- **THEN** the write is sent once and the self-test reads off

#### Scenario: Stuck relay at start
- **WHEN** the installer turned the stuck relay check on, the controller restarts in state 0x08, and the installer turns the check off with its confirmation
- **THEN** the write is sent once and the check reads off

#### Scenario: Boot lock that Nova cannot release
- **WHEN** the controller is in state 0xFE with its boot lock shown and without a vehicle, and the installer turns the boot lock off with its confirmation
- **THEN** the write is sent once, the boot lock reads off and the controller stays asleep

### Requirement: Other writes in a fault are refused
In any state other than 0x08, a request that turns the stuck relay check off SHALL be refused with 409 `controller_state_unknown` while a stuck relay was seen or the controller reports the flag 0x0002. Every other write in a fault state, in 0x00 or with the lock shown SHALL be refused with 409 `controller_state_unknown`.

#### Scenario: Cable without a rating
- **WHEN** the controller reports fault state 0x10 and a request turns the detection off
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Boot lock off while the controller waits awake
- **WHEN** the controller is in state 0x00 with its boot lock shown and a request turns the boot lock off with its confirmation
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Stuck relay check in a start state
- **WHEN** the controller is in state 0x00, or in 0xFE with its boot lock shown, and a request turns the stuck relay check off with its confirmation
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Stuck relay seen, then hidden by a pause
- **WHEN** the controller reported 0x08, now reads 0xFE with its boot lock released, and a request turns the stuck relay check off with its confirmation
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Check of another fault
- **WHEN** the controller reports state 0x09 and a request turns the ground check off with its confirmation
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Check that a plug-out ends
- **WHEN** the controller is in state 0x00 with its boot lock shown and a request turns the diode check off with its confirmation
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Self-test failed with a vehicle
- **WHEN** the controller reports state 0x09 with its vehicle flag and a request turns the self-test off with its confirmation
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Turn on during a fault
- **WHEN** the controller reports state 0x0F and a request turns the detection on
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Another fault
- **WHEN** the controller reports fault state 0x07 and a request turns the detection off
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

### Requirement: A controller setting is written once and read back
Nova SHALL write only when the value read differs from the one asked for, and at most once per request. After any outcome of the write, a timeout included, it SHALL resync, and the value read SHALL decide: 200 when it is the one asked for; otherwise 409 `command_refused` when the controller answered the write with its sequence id, and 504 `outcome_unknown` when it did not or when the value cannot be read.

#### Scenario: Already set
- **WHEN** the installer asks for the value that the controller already has
- **THEN** the response is 200 and no write is sent

#### Scenario: Reply lost
- **WHEN** the write is applied and its reply is lost
- **THEN** the write is not sent again and the response is 200

#### Scenario: Write lost
- **WHEN** the write never reaches the controller
- **THEN** it is not sent again, the response is 504 `outcome_unknown` and the resource shows the value unchanged

#### Scenario: Controller without the setting
- **WHEN** a v9 controller refuses the command
- **THEN** the response is 409 `command_refused` and the resource shows the value unchanged

#### Scenario: Refusal without a sequence id
- **WHEN** the controller answers the write with a bare `$NK`
- **THEN** the write is not sent again, the response is 504 `outcome_unknown` and the resource shows the value unchanged

#### Scenario: Controller restarts during the write
- **WHEN** the controller restarts before it answers
- **THEN** the write is not sent again, and the value read in the resync decides the answer

### Requirement: One controller setting at a time, within a time limit
Nova SHALL send the write within 3000 ms of the request or not at all, and SHALL answer within 12 s, with 504 `outcome_unknown` if the outcome is not known by then. Until the write has ended, another one SHALL be refused with 503 `busy`, even if the client of the first is gone. A write during a factory reset, a firmware update or a restart of Nova SHALL also be refused with 503 `busy`.

#### Scenario: Second request
- **WHEN** a second change is requested while the first is not ended
- **THEN** the response is 503 `busy` and only the first is written

#### Scenario: Link busy
- **WHEN** the frame could not leave within 3000 ms of the request
- **THEN** it is never sent and the response is 503 `busy`

#### Scenario: During a firmware update
- **WHEN** a firmware update is in progress, or starts before the write is sent, and a request changes a setting
- **THEN** the response is 503 `busy` and nothing is written

### Requirement: Cable detection is offered where the controller can switch it
Nova SHALL report the cable detection as changeable on controllers of generation 9 and later. On generation 8 it SHALL be reported as not changeable: on for the builds that always read the cable, off for the others. A write there SHALL be refused with 409 `command_refused` and send nothing.

#### Scenario: Version 8 controller that reads the cable
- **WHEN** the controller reports `8.2.3.T2`
- **THEN** the detection reads on and cannot be changed

#### Scenario: Version 8 controller without it
- **WHEN** the controller reports `8.2.3.EU`
- **THEN** the detection reads off and cannot be changed

#### Scenario: Cable detection on newer controllers
- **WHEN** the controller reports `9.4.3.core.lcd` or `10.0.0`
- **THEN** the detection can be changed

### Requirement: Turning the cable detection off needs a confirmation
A request that turns the detection off SHALL be refused with 422 `confirmation_required`, and send nothing, unless its member `confirm` names this setting.

#### Scenario: Off without a confirmation
- **WHEN** an installer puts `cable_detection` false with no confirmation
- **THEN** the response is 422 `confirmation_required` and the detection stays on

#### Scenario: Confirmation of another setting
- **WHEN** the request holds `cable_detection` false and `confirm` names another setting
- **THEN** the response is 422 `confirmation_required` and nothing is sent

### Requirement: The cable rating limits the charge once detection is on
With the detection on, the cable rating SHALL be a cap of the permitted current as soon as Nova reads it after a plug-in. A cable without a rating, or a short-circuited one, SHALL be reported as the controller's fault and SHALL NOT be cleared by Nova.

#### Scenario: 20 A cable
- **WHEN** the detection is on, the user limit is 32 A and a cable rated 20 A is plugged in
- **THEN** the permitted current is 20000 mA and the binding limit is `cable`

#### Scenario: Attached cable without a rating
- **WHEN** the detection is on and the controller reports fault state 0x10
- **THEN** the status is a fault with code 16 and no command is sent to clear it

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
The resource SHALL report the service level, 1 or 2, and whether the controller detects it by itself. An installer SHALL be able to set 1 or 2, which ends the detection, only while the controller sleeps, as in Off, with its boot lock released, its own delay timer not set and the heartbeat verified; otherwise 409 `controller_state_unknown`. Nova SHALL NOT turn the detection on. After the write, it SHALL send the grid voltage again and SHALL NOT take the change for a restart.

#### Scenario: Wrong detection corrected
- **WHEN** the charger is in Off, the controller detected level 1 and the installer sets level 2
- **THEN** the controller reads level 2 without automatic detection, and the grid voltage in force is sent again

#### Scenario: Right level, found by detection
- **WHEN** the charger is in Off, the controller detected level 2 by itself and the installer sets level 2
- **THEN** the write is sent and the controller reads level 2 without automatic detection

#### Scenario: Delay timer of the controller
- **WHEN** the charger is in Off, the controller's own delay timer is set and the installer sets level 2 or turns the boot lock off
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Not in Off
- **WHEN** the controller is in state 0x01 and the installer sets level 2
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

### Requirement: An installer can turn each safety check on or off
An installer SHALL be able to turn on or off the GFCI self-test, the diode, ventilation, ground, stuck relay, temperature and over-current checks, and the boot lock. A check that this controller lacks SHALL be reported as not changeable, and a write refused with 409 `command_refused`. While a check other than the GFCI self-test is off, the warning `safety_check_disabled` SHALL stay active.

#### Scenario: Ground check off
- **WHEN** the installer turns the ground check off with its confirmation
- **THEN** it reads off and the warning `safety_check_disabled` is active

#### Scenario: Ground check restored
- **WHEN** the ground check is the only check off and the installer turns it on
- **THEN** it reads on and the warning `safety_check_disabled` ends

#### Scenario: GFCI self-test off
- **WHEN** the installer turns the GFCI self-test off with its confirmation
- **THEN** it reads off, no warning is raised, and no other setting of the controller changes

#### Scenario: Check that this controller lacks
- **WHEN** the controller reports `8.2.3.T2` and a request turns the over-current check off with its confirmation
- **THEN** the response is 409 `command_refused` and nothing is sent

#### Scenario: Controller where one flag holds two checks
- **WHEN** the installer turns the over-current check off, or the temperature check off, on a controller that keeps both in one flag
- **THEN** both read off, and turning either one on again makes both read on

#### Scenario: Boot lock restored
- **WHEN** the boot lock was the only check off and the installer turns it on
- **THEN** it reads on, the warning `safety_check_disabled` ends, no controller restart is reported and the charger stays ready

#### Scenario: Controller restart with the boot lock restored
- **WHEN** the boot lock was turned on and the controller restarts
- **THEN** it allows no charge until Nova releases the lock, after the current and the grid voltage are set again

### Requirement: Turning a safety check off needs a confirmation
In every state of the controller, a request that turns a safety check or the boot lock off SHALL be refused with 422 `confirmation_required`, and send nothing, unless its member `confirm` names this setting. Turning one on SHALL need none.

#### Scenario: Without a confirmation
- **WHEN** a request turns the GFCI self-test off without `confirm`
- **THEN** the response is 422 `confirmation_required` and nothing is sent

#### Scenario: Confirmation of another check
- **WHEN** a request turns the ground check off and `confirm` names the diode check
- **THEN** the response is 422 `confirmation_required` and nothing is sent

### Requirement: Current sensor calibration
The resource SHALL report the scale and the offset (mA) read from the controller. An installer SHALL be able to set both together, to any value that the controller can store: -32768 to 32767. Outside, the request SHALL be refused with 422 `invalid_field`. No other bound SHALL apply. While the calibration is not read, it SHALL be null and not changeable.

#### Scenario: Correction
- **WHEN** the scale is 220 and the installer sets 214 with an offset of 0 mA
- **THEN** the controller reads 214 and 0

#### Scenario: Large change
- **WHEN** the scale is 220 and the installer sets 37 with an offset of -135 mA
- **THEN** the controller reads 37 and -135

#### Scenario: Value that the controller cannot store
- **WHEN** a request asks for a scale of 40000
- **THEN** the response is 422 `invalid_field` and nothing is sent

#### Scenario: Older controller and a negative offset
- **WHEN** the installer sets an offset of -135 mA and the controller then reads -2865 mA
- **THEN** the request is not reported as done and the resource shows -2865 mA

### Requirement: Display backlight type
An installer SHALL be able to choose a colour or a monochrome backlight for the controller's display, without a confirmation. The controller's settings read in the resync SHALL decide the outcome.

#### Scenario: Monochrome
- **WHEN** the installer chooses monochrome
- **THEN** the controller's settings read monochrome

#### Scenario: Controller without a colour display
- **WHEN** the controller refuses the command
- **THEN** the response is 409 `command_refused` and the type shown is unchanged

### Requirement: Reset of the fault counters
An installer SHALL be able to reset the three fault counters of the controller, with a confirmation, on controllers of generation 9 and later. The value 0 SHALL be the only one accepted. When a new reading shows the three at 0, the response SHALL be 200 and nothing sent. Nova's own energy meter SHALL NOT change.

#### Scenario: Reset
- **WHEN** the counters read 0, 14 and 0 and the installer confirms the reset on a v9 controller
- **THEN** they read 0, 0 and 0, and the total energy shown by Nova is unchanged

#### Scenario: Without a confirmation
- **WHEN** a request resets the counters without `confirm`
- **THEN** the response is 422 `confirmation_required` and nothing is sent

#### Scenario: Controller without the command
- **WHEN** a v9 controller answers the reset with `$NK`
- **THEN** the response is 409 `command_refused` and the counters are unchanged

#### Scenario: Version 8 controller
- **WHEN** the controller is of generation 8
- **THEN** the reset is reported as unavailable, a request is refused with 409 `command_refused`, and nothing is sent

### Requirement: Calibration and counters are judged on a reading after the write
After a write of the calibration or a reset of the counters, the first reading of that value sent after the resync SHALL decide the response. A reading made before the write SHALL NOT count. If this reading is refused or gets no answer, the response SHALL be 504 `outcome_unknown`.

#### Scenario: Reply lost, reset done
- **WHEN** the reset is applied, its reply is lost and the counters then read 0, 0 and 0
- **THEN** the reset is not sent again and the response is 200

#### Scenario: Reading refused
- **WHEN** the calibration is written and the controller then refuses to give it
- **THEN** the response is 504 `outcome_unknown` and the write is not sent again

### Requirement: Access to the resources of the controller
`installer/controller` SHALL always need an installer session. `installer/controller/calibration` SHALL belong to the Energy counter page and `installer/controller/display` to the page Light and screen: they need a session unless that page is open.

#### Scenario: Energy counter open
- **WHEN** only Energy counter is open and a client without a token reads the three resources
- **THEN** the calibration answers 200, and the two others 401

#### Scenario: Light and screen open
- **WHEN** only Light and screen is open and a client without a token changes the display type
- **THEN** it is written, and the same client with only Firmware open gets 401

### Requirement: Already set is judged on a new reading
Nova SHALL answer that a setting already has the value asked for only on a reading of that setting sent after the request. If it is not answered, the response SHALL be 409 `controller_state_unknown` and nothing written. A setting that the last reading shows different SHALL be written without this new reading.

#### Scenario: Check turned off on the controller's own menu
- **WHEN** the last sync showed the ground check on, somebody then turned it off on the controller's display, and the installer asks for it on
- **THEN** the check is read again, `$FF G 1` is sent, and the response is 200 once the check reads on

#### Scenario: Still set
- **WHEN** the last sync showed the ground check on, nobody changed it, and the installer asks for it on
- **THEN** the check is read again, nothing is written and the response is 200

#### Scenario: Reading lost
- **WHEN** the installer asks for the value that Nova last read, and the new reading gets no answer
- **THEN** the response is 409 `controller_state_unknown` and nothing is written

#### Scenario: Counter that rose since
- **WHEN** the counters last read 0, 0 and 0, a fault was counted since, and the installer confirms the reset
- **THEN** the counters are read again and the reset is sent
