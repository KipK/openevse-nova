## ADDED Requirements

### Requirement: Option to disable while paused in the UI
The Installer section SHALL offer the option, with a text that says to use it only if a vehicle does not accept ordinary pauses. During such a pause, the Charge screen SHALL show the pause and its cause as usual, and SHALL NOT say that the vehicle is unplugged.

#### Scenario: During the pause
- **WHEN** the status is paused and `vehicle_connected` is null with the link up
- **THEN** the screen shows the pause and its cause, with the resume action
