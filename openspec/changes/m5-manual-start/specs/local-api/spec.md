## ADDED Requirements

### Requirement: The API names the wait for a start
While a car waits by `manual-start`, `closed_gates` SHALL include `manual_start` and `paused_by` SHALL be `gate`. `POST /api/v1/commands/resume` SHALL be the start; when it is refused because the car is known absent, the 409 "gate_closed" SHALL name `manual_start`. The state document SHALL fit its buffer with every set of gates that can be closed together.

#### Scenario: Start over HTTP
- **WHEN** a car is connected, only `manual_start` is closed, and a client posts a resume
- **THEN** the command is accepted and a later state no longer lists `manual_start`

#### Scenario: No car
- **WHEN** no car is connected, its absence is known and a client posts a resume
- **THEN** the response is 409 "gate_closed" with `gates: ["manual_start"]`, and a car plugged in later waits

#### Scenario: Widest state
- **WHEN** every value is at its longest and every gate that can be closed with `manual_start` is closed
- **THEN** the document is no longer than the widest one without it

## MODIFIED Requirements

### Requirement: Wake options in the API
`GET` and `PUT /api/v1/installer/wake` SHALL read and store `wake_vehicle`, `short_charge` and `manual_start` (option of `manual-start`), true or false, all required, and answer the document as stored. The route SHALL belong to the page Vehicle. A change SHALL increase `installer.system_rev`, and no stream message SHALL carry the options.

#### Scenario: Stored
- **WHEN** an installer session puts {"wake_vehicle": true, "short_charge": false, "manual_start": false}
- **THEN** the response is 200 with the same document, it applies without a restart of Nova, and every stream client receives a higher `installer.system_rev`

#### Scenario: Page protected
- **WHEN** the page Vehicle is protected and a client without a session reads or writes the resource
- **THEN** the response is 401 "unauthorized" and nothing changes

#### Scenario: Write failed
- **WHEN** the write fails
- **THEN** the response is 503 "storage_error" and the options before stay in force

#### Scenario: Field missing
- **WHEN** an installer session puts {"wake_vehicle": true, "short_charge": false}
- **THEN** the response is 400 "invalid_body" and nothing changes

### Requirement: State reports vehicle presence
The state SHALL include `vehicle_connected`: true when a fresh controller reading shows state B or C, or the EV-connected flag in state A or sleeping; false when a fresh reading shows state A or sleeping without that flag; null otherwise, including while the link is not up, the reading is stale, or Nova's charger snapshot is older than its maximum age. With the option of `manual-start` on and no badge required, it SHALL be null instead of false under the boot lock.

#### Scenario: Paused with a vehicle plugged
- **WHEN** the controller sleeps with the EV-connected flag set on a fresh reading
- **THEN** `vehicle_connected` is true

#### Scenario: Unknown
- **WHEN** the link is down
- **THEN** `vehicle_connected` is null

#### Scenario: Nova stalled
- **WHEN** the charger snapshot is older than its maximum age while the last snapshot showed a vehicle and `link: up`
- **THEN** `vehicle_connected` is null and `current_ma` and `power_w` are marked stale

#### Scenario: Asleep under the boot lock
- **WHEN** a fresh reading shows the controller asleep with its boot lock (0x4000) and no EV-connected flag, the option of `manual-start` being on and no badge required
- **THEN** `vehicle_connected` is null, because the controller does not read the pilot

#### Scenario: Under the boot lock without the option
- **WHEN** the same reading comes with the option off
- **THEN** `vehicle_connected` is false, MQTT publishes `OFF` and the page shows an unplugged charger, as before this option
