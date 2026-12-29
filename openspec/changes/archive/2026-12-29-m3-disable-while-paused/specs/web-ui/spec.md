## ADDED Requirements

### Requirement: Wake options on the Vehicle page
The Vehicle page SHALL offer both options, each as one switch with a short text: the first may help a vehicle that does not start after a pause; the second charges for 30 s at plug-in, also without sun or outside the slots. No text SHALL promise that a vehicle will wake. The switches SHALL NOT depend on MQTT.

#### Scenario: Turned on
- **WHEN** the installer turns a switch on and saves
- **THEN** the page shows it on, and does not ask for a restart

#### Scenario: MQTT not set
- **WHEN** MQTT is not set
- **THEN** both switches can still be changed and saved

### Requirement: The Charge screen tells about the wake
The Charge screen SHALL say that Nova is waking the vehicle while `vehicle_wake` is `waking`, and for `no_answer` that the vehicle asks for no current: it may be full, wait for its own timer, or be asleep. For `short` it SHALL say that a short charge at 8 A runs, in place of what limits the current, and show the permitted current as the allowed maximum.

#### Scenario: During the switch-off
- **WHEN** `vehicle_wake` is "waking" and `vehicle_connected` is null
- **THEN** the screen says that Nova is waking the vehicle, not that it is unplugged, and the pause button stays

#### Scenario: Given up
- **WHEN** `vehicle_wake` is "no_answer"
- **THEN** the screen shows the sentence without calling it a fault

#### Scenario: Short charge
- **WHEN** `vehicle_wake` is "short", the permitted current 8 A and the limit chosen 10 A
- **THEN** the allowed maximum is 8 A, and no banner names another limit
