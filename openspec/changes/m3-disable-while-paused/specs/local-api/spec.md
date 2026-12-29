## MODIFIED Requirements

### Requirement: State lists every current cap
The state SHALL include `limits.caps` with one member per cap source (`comms_loss`, `cable`, `controller_max`, `installer`, `user`, `load_shedding`, `solar`), each the value in mA that entered the minimum, stale-safe values included, or null when that cap is not active. The minimum of the non-null members SHALL equal `permitted_ma`, except while `vehicle_wake` is `short`: `permitted_ma` is then the lower of it and 8000, and `binding` still names the lowest cap.

#### Scenario: Cable below the user limit
- **WHEN** the cable rating is 13000 mA, the user limit 16000 mA and the installer maximum 32000 mA, link up, shedding disabled, mode Normal
- **THEN** `caps` has cable 13000, user 16000, installer 32000, `comms_loss` null, `load_shedding` null, `solar` null, and `permitted_ma` is 13000

#### Scenario: Caps agree with the permitted current
- **WHEN** any combination of cap inputs is resolved, without a short charge at plug-in
- **THEN** the minimum of the non-null caps equals `permitted_ma`

#### Scenario: Load shedding binds
- **WHEN** the load shedding cap is 11000 mA and every other cap is higher
- **THEN** `caps.load_shedding` is 11000, `binding` is `load_shedding` and `permitted_ma` is 11000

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
The state of the charger and its stream SHALL carry `vehicle_wake`: null, `waking` while a try runs, `no_answer` after the last one failed, or `short` during the short charge at plug-in and its delay before the start, while no pause, stop or gate holds it.

#### Scenario: Try running
- **WHEN** Nova has sent the `$FS` of a try
- **THEN** `vehicle_wake` is "waking", also while `vehicle_connected` is null

#### Scenario: Short charge
- **WHEN** a short charge runs with a user limit of 10000 mA
- **THEN** `vehicle_wake` is "short" and `limits.permitted_ma` is 8000

#### Scenario: Options off
- **WHEN** both options are off
- **THEN** `vehicle_wake` is null
