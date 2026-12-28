# controller-settings Specification

## Purpose

Defines how an installer reads and changes the settings that the controller keeps in its own memory, so that each write is authorized, sent once, made without a vehicle and confirmed by reading the controller again.

## Requirements

### Requirement: Installer resource for controller settings
`GET /api/v1/installer/controller` SHALL return each controller setting that Nova knows, with its value, null until read, and whether it can be changed on this controller. `PUT` SHALL take exactly one setting and answer 200 with the whole resource as read back. Both SHALL need an installer session. Nova SHALL NOT store a copy, and a factory reset of Nova SHALL NOT change the controller.

#### Scenario: Turn the detection on
- **WHEN** an installer puts `cable_detection` true on a v9 controller without a vehicle
- **THEN** the response is 200 with `cable_detection` true, as read from the controller

#### Scenario: Without a session
- **WHEN** a client without an installer session sends the same request
- **THEN** the response is 401 and nothing is sent to the controller

#### Scenario: Two settings at once
- **WHEN** a request holds two settings, or none
- **THEN** the response is 422 and nothing is sent to the controller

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

### Requirement: A setting can be turned off in the fault that it causes
A cable input shorted at start can show as 0x0F, as 0x00, or as 0xFE with the boot lock shown. Nova SHALL accept to turn the cable detection off in these three cases too, on a state read for the request without the vehicle flag. Every other write in these cases, and every write in another fault state, SHALL be refused with 409 `controller_state_unknown`.

#### Scenario: Cable input shorted at start
- **WHEN** the detection is on, the controller reports state 0x0F without a vehicle, and the installer turns the detection off with its confirmation
- **THEN** the write is sent once and the detection reads off

#### Scenario: The same, paused by Nova
- **WHEN** the detection is on, the controller reports state 0xFE with its boot lock and without a vehicle, and the installer turns the detection off with its confirmation
- **THEN** the write is sent once and the detection reads off

#### Scenario: Cable without a rating
- **WHEN** the controller reports fault state 0x10 and a request turns the detection off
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
Nova SHALL report the cable detection as changeable on controllers of generation 9. On generation 8 it SHALL be reported as not changeable: on for the builds that always read the cable, off for the others. A write there SHALL be refused with 409 `command_refused` and send nothing.

#### Scenario: Version 8 controller that reads the cable
- **WHEN** the controller reports `8.2.3.T2`
- **THEN** the detection reads on and cannot be changed

#### Scenario: Version 8 controller without it
- **WHEN** the controller reports `8.2.3.EU`
- **THEN** the detection reads off and cannot be changed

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
