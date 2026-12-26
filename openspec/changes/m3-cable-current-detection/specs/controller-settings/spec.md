## Purpose

Defines how an installer reads and changes the settings that the controller keeps in its own memory, so that each write is authorized, sent once, made without a vehicle and confirmed by reading the controller again.

## ADDED Requirements

### Requirement: Installer resource for controller settings
`GET /api/v1/installer/controller` SHALL return the controller settings that Nova can change, each with its value and whether this controller supports it. `PUT` SHALL take exactly one setting and answer 200 with the whole resource as read back from the controller. Both SHALL need an installer session. Nova SHALL NOT store a copy: the controller holds the value, and a factory reset of Nova SHALL NOT change it.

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
Nova SHALL refuse a write with 409 `vehicle_connected` while a vehicle is connected, and with 409 `controller_state_unknown` unless the link is synced and the controller state was read at most 5000 ms ago as "no vehicle". The condition SHALL be checked again right before the frame is sent.

#### Scenario: Vehicle connected
- **WHEN** the installer changes a setting while a vehicle is connected
- **THEN** the response is 409 `vehicle_connected` and nothing is sent

#### Scenario: Plugged in between the request and the frame
- **WHEN** the vehicle is plugged in after the request was accepted and before the frame left
- **THEN** the frame is not sent and the response is 409 `vehicle_connected`

#### Scenario: Link down
- **WHEN** the link to the controller is down
- **THEN** the response is 409 `controller_state_unknown` and nothing is sent

### Requirement: A controller setting is written once and read back
Nova SHALL write only when the value read from the controller differs from the one asked for, and SHALL send the write at most once per request. After any outcome of the write, a timeout included, Nova SHALL run a resync, and the value it reads SHALL decide the answer: 200 when it is the one asked for, 409 `command_refused` when it is not, 504 `outcome_unknown` when it cannot be read.

#### Scenario: Already set
- **WHEN** the installer asks for the value that the controller already has
- **THEN** the response is 200 and no write is sent

#### Scenario: Reply lost
- **WHEN** the write is applied and its reply is lost
- **THEN** the write is not sent again and the response is 200

#### Scenario: Controller without the setting
- **WHEN** a v9 controller refuses the command
- **THEN** the response is 409 `command_refused` and the resource shows the value unchanged

#### Scenario: Controller restarts during the write
- **WHEN** the controller restarts before it answers
- **THEN** the write is not sent again, and the value read in the resync decides the answer

### Requirement: Cable detection is offered where the controller can switch it
Nova SHALL offer the cable detection as a setting on controllers of generation 9. On generation 8 it SHALL be reported as fixed: on for the builds that always read the cable, off for the others. A write there SHALL be refused with 409 `command_refused` and send nothing.

#### Scenario: Version 8 controller that reads the cable
- **WHEN** the controller reports `8.2.3.T2`
- **THEN** the detection reads on and cannot be changed

#### Scenario: Version 8 controller without it
- **WHEN** the controller reports `8.2.3.EU`
- **THEN** the detection reads off and cannot be changed

### Requirement: Turning the cable detection off needs a confirmation
A request that turns the detection off SHALL be refused with 422 `confirmation_required`, and send nothing, unless it carries an explicit confirmation.

#### Scenario: Off without a confirmation
- **WHEN** an installer puts `cable_detection` false with no confirmation
- **THEN** the response is 422 `confirmation_required` and the detection stays on

### Requirement: The cable rating limits the charge once detection is on
With the detection on, the cable rating SHALL be a cap of the permitted current as soon as Nova reads it after a plug-in. A cable without a rating, or a short-circuited one, SHALL be reported as the controller's fault and SHALL NOT be cleared by Nova.

#### Scenario: 20 A cable
- **WHEN** the detection is on, the user limit is 32 A and a cable rated 20 A is plugged in
- **THEN** the permitted current is 20000 mA and the binding limit is `cable`

#### Scenario: Attached cable without a rating
- **WHEN** the detection is on and the controller reports fault state 0x10
- **THEN** the status is a fault with code 16 and no command is sent to clear it
