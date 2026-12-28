## ADDED Requirements

### Requirement: Wake options in the API
`GET` and `PUT /api/v1/installer/wake` SHALL read and store `wake_vehicle` and `short_charge`, true or false, both required, and answer the document as stored. The route SHALL belong to the page Vehicle. A change SHALL increase `installer.system_rev`, and no stream message SHALL carry the options.

#### Scenario: Stored
- **WHEN** an installer session puts {"wake_vehicle": true, "short_charge": false}
- **THEN** the response is 200 with the same document, it applies without a restart of Nova, and every stream client receives a higher `installer.system_rev`

#### Scenario: Page protected
- **WHEN** the page Vehicle is protected and a client without a session reads or writes the resource
- **THEN** the response is 401 "unauthorized" and nothing changes

#### Scenario: Write failed
- **WHEN** the write fails
- **THEN** the response is 503 "storage_error" and the options before stay in force

### Requirement: The state carries the wake
The state of the charger and its stream SHALL carry `vehicle_wake`: null, `waking` while a try runs, or `no_answer` after the last one failed.

#### Scenario: Try running
- **WHEN** Nova has sent the `$FS` of a try
- **THEN** `vehicle_wake` is "waking", also while `vehicle_connected` is null

#### Scenario: Options off
- **WHEN** the wake option is off
- **THEN** `vehicle_wake` is null
