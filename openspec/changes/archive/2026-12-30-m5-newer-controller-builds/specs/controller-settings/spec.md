## MODIFIED Requirements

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
