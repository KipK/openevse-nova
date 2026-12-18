# Spec Delta

## ADDED Requirements

### Requirement: State reports the energy meter
The state SHALL include `energy` with Nova's meter: `session_wh`, `session_charge_time_s`, `session_open` and `total_wh`. It SHALL include `measurements.power_w`, the charging power over every phase of the charger, as a measurement with the age and stale flag of the current reading, or null when that current is null, negative or above 80000 mA. These values SHALL come from Nova's meter, never from the controller's energy reading.

#### Scenario: Three-phase charge
- **WHEN** the phase count is 3, the nominal voltage 230000 mV and the last current reading 16000 mA, 400 ms old
- **THEN** `measurements.power_w.value` is 11040 with `age_ms` 400

#### Scenario: After unplug
- **WHEN** a 12400 Wh session ended with the vehicle unplugged
- **THEN** `energy.session_wh` is 12400 and `energy.session_open` is false

#### Scenario: Fresh unit
- **WHEN** no meter was ever saved
- **THEN** `energy.total_wh` is 0 and `energy.session_open` is false

### Requirement: Installer energy resource
With an installer session, `GET /api/v1/installer/energy` SHALL return `total_wh`, `import_allowed`, and the controller's lifetime energy read with one `$GU` at that request, as `controller_total_wh` and `import_wh` (the total an import would set). Both SHALL be null when the read fails, the link is not up, another read is pending, or no answer comes within 5000 ms.

#### Scenario: Read before an import
- **WHEN** an installer session reads the energy resource with 3 phases, no open session, and the controller reports 400000 Wh
- **THEN** the answer holds `controller_total_wh` 400000, `import_wh` 1200000 and `import_allowed` true

#### Scenario: Link down
- **WHEN** the energy resource is read while the link is down
- **THEN** the answer is 200 with `controller_total_wh` and `import_wh` null

### Requirement: Installer energy import
With an installer session, `POST /api/v1/installer/energy/import` with `{"controller_total_wh": n}` SHALL run the meter import and answer 200 with the new `total_wh` once it is saved. A save not finished within 5000 ms SHALL answer 504 "save_pending" and still complete.

#### Scenario: Import
- **WHEN** an installer session posts `{"controller_total_wh": 400000}` single-phase on a meter allowing an import, with no open session and `$GU` reporting 400000 Wh
- **THEN** the answer is 200 with `total_wh` 400000

### Requirement: Installer energy import refusals
The import route SHALL refuse, changing nothing, with 409 "import_not_allowed", "controller_total_changed", "session_changing" or "image_not_confirmed", and with 503 "link_not_ready" (link not up or no `$GU` answer within 5000 ms), "busy" (an import or reset pending) or "storage_error".

#### Scenario: Second import
- **WHEN** an installer session posts an import after one was done since the last reset
- **THEN** the answer is 409 with code "import_not_allowed" and the meter is unchanged

#### Scenario: Import during an unplug
- **WHEN** an import is posted after one status reading without a vehicle and before the session closed
- **THEN** the answer is 409 with code "session_changing" and the meter is unchanged

#### Scenario: Import before the image mark
- **WHEN** an import is posted before the running image is marked valid
- **THEN** the answer is 409 with code "image_not_confirmed" and the meter is unchanged

### Requirement: Installer energy reset
With an installer session, `POST /api/v1/installer/energy/reset` SHALL need the body `{"confirm": "energy-reset"}`, SHALL run the meter reset and answer 200 once it is saved. It SHALL answer, changing nothing: 400 without the confirmation, 409 "image_not_confirmed", 503 "busy" (an import or reset pending) or 503 "storage_error". A save not finished within 5000 ms SHALL answer 504 "save_pending" and still complete.

#### Scenario: Unconfirmed reset
- **WHEN** an installer session posts `{}` to the reset route
- **THEN** the answer is 400 and the meter is unchanged

#### Scenario: Confirmed reset
- **WHEN** an installer session posts `{"confirm": "energy-reset"}` with a meter at 1235000 Wh
- **THEN** the answer is 200 and the next state shows `energy.total_wh` 0

### Requirement: Installer limits carry the phase count
`GET /api/v1/installer/limits` SHALL return `phases` (1 or 3) and `phases_defaulted` (read from a record without a phase count) with `max_current_ma`, and every PUT SHALL carry both values. A PUT without `phases` SHALL be refused with 400 "invalid_body". A three-phase PUT while the new record format cannot be written yet (before the image mark) SHALL be refused with 409 "image_not_confirmed". Nothing is stored in either case.

#### Scenario: Read the limits
- **WHEN** an installer session reads the limits of a three-phase unit with a 32000 mA maximum
- **THEN** the answer holds `max_current_ma` 32000 and `phases` 3

#### Scenario: Three-phase before the image mark
- **WHEN** an installer session PUTs {"max_current_ma": 16000, "phases": 3} before the image mark, on a unit whose installer record predates the phase count, while 32000 mA runs
- **THEN** the response is 409 "image_not_confirmed", nothing is queued, and a following PUT {"max_current_ma": 16000, "phases": 1} applies 16000 mA

#### Scenario: Defaulted phase count
- **WHEN** the installer record predates the phase count
- **THEN** the limits read `phases` 1 and `phases_defaulted` true

#### Scenario: PUT without a phase count on a commissioned unit
- **WHEN** an installer session PUTs {"max_current_ma": 16000} on a commissioned unit
- **THEN** the response is 400 with code "invalid_body" and the stored maximum and phase count are unchanged

## MODIFIED Requirements

### Requirement: State resource
`GET /api/v1/state` SHALL return the charger's canonical state: status, mode, user, installer, permitted and binding limits, closed gates, requested current, measurements with their age and staleness, the energy meter, resume delay, clock status, commissioning and PIN status, warnings, the settings revision and the last event sequence number.

#### Scenario: Requested, effective and measured current
- **WHEN** the user limit is 16000 mA, the cable cap 20000 mA and the controller reports 15800 mA
- **THEN** the state shows permanent_ma 16000, permitted_ma 16000 with binding "user", and a measured current_ma of 15800 with its age_ms

#### Scenario: Never-observed measurement
- **WHEN** no voltage reading was ever received
- **THEN** voltage_mv is null

### Requirement: Installer limits resource applies in place
With an installer session, PUT /api/v1/installer/limits SHALL validate and store the installer maximum and the phase count, then apply them without a restart. Installer writes SHALL be serialised, and the charger SHALL only ever receive the latest accepted value (stored, or an unsaved decrease), so an older value never lands after a newer one. If not confirmed within 1000 ms, the response SHALL be 504 "stored_apply_pending".

#### Scenario: Installer lowers the maximum through the API
- **WHEN** an installer session PUTs {"max_current_ma": 16000, "phases": 1} while charging at 32000 mA
- **THEN** the response is 200 and `$SC 16 V` is the next control frame, without a restart

#### Scenario: Two PUTs with a stalled core
- **WHEN** a PUT of 32000 mA gets 504 because the charger loop stalls, then a PUT of 16000 mA is stored before the loop resumes
- **THEN** once the loop resumes the charger applies 16000 mA and never 32000 mA, and the stored value is 16000 mA

#### Scenario: Commissioning sets the running limit
- **WHEN** an installer session PUTs {"max_current_ma": 32000, "phases": 3} on a fresh unit
- **THEN** the running permanent limit is 32000 mA, not 6000 mA, the stored user record holds 32000 mA, and the phase count is 3

#### Scenario: Commissioning without a phase count
- **WHEN** an installer session PUTs {"max_current_ma": 32000} on a fresh unit
- **THEN** the response is 400 with code "invalid_body", nothing is stored and the gate stays closed

#### Scenario: Invalid installer value
- **WHEN** an installer session PUTs {"max_current_ma": 100000, "phases": 1}
- **THEN** the response is 422 with code "invalid_field", field "max_current_ma", and nothing is stored or applied

#### Scenario: Invalid phase count
- **WHEN** an installer session PUTs {"max_current_ma": 32000, "phases": 2}
- **THEN** the response is 422 with code "invalid_field", field "phases", and nothing is stored or applied

#### Scenario: Storage failure on an increase
- **WHEN** the record write fails during a PUT that raises the maximum
- **THEN** the response is 503 "storage_error" and the running maximum is unchanged

#### Scenario: Storage failure on a decrease
- **WHEN** the record write fails during a PUT that lowers the maximum
- **THEN** the lower maximum is applied, the response is 200 with "saved": false, and the warning "installer configuration not saved" is shown

#### Scenario: Failed write above an unsaved decrease
- **WHEN** 32000 mA is stored, 16000 mA is running unsaved, and a PUT of 24000 mA fails to write
- **THEN** the response is 503 "storage_error" and the charger stays at 16000 mA

#### Scenario: Unsaved decrease while an older value is in flight
- **WHEN** a PUT of 32000 mA is waiting for the stalled charger loop and a PUT of 16000 mA fails to write
- **THEN** once the loop resumes the charger ends at 16000 mA and never stays at 32000 mA

### Requirement: State reports vehicle presence
The state SHALL include `vehicle_connected`: true when a fresh controller reading shows state B or C, or the EV-connected flag in state A or sleeping; false when a fresh reading shows state A or sleeping without that flag; null otherwise, including while the link is not up, the reading is stale, or Nova's charger snapshot is older than its maximum age.

#### Scenario: Paused with a vehicle plugged
- **WHEN** the controller sleeps with the EV-connected flag set on a fresh reading
- **THEN** `vehicle_connected` is true

#### Scenario: Unknown
- **WHEN** the link is down
- **THEN** `vehicle_connected` is null

#### Scenario: Nova stalled
- **WHEN** the charger snapshot is older than its maximum age while the last snapshot showed a vehicle and `link: up`
- **THEN** `vehicle_connected` is null and `current_ma` and `power_w` are marked stale

### Requirement: State carries the installer resource revisions
The state SHALL include `installer.limits_rev` and `installer.system_rev`, counters that start at 0 at boot and increase whenever the `GET /api/v1/installer/limits` or `.../system` document would change; a change counts as a state change for the stream. No stream message SHALL carry the fields of those documents named in the scenario below.

#### Scenario: Limits stored by another client
- **WHEN** an installer stores a new installer maximum
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.limits_rev` is higher than before, and no stream message contains `max_current_ma`

#### Scenario: Installer data stays off the stream
- **WHEN** every kind of stream message is rendered with the installer resources at their widest
- **THEN** none contains the field `max_current_ma`, `phases`, `phases_defaulted`, `saved`, `apply_pending`, `nominal_voltage_mv`, `extra_host_names`, `wifi_psk_set`, `sntp_server`, `controller_total_wh`, `import_wh` or `import_allowed` (the `info` message keeps its own `hostname` and station SSID)

## REMOVED Requirements

### Requirement: State reports the session charging time
**Reason**: The controller's elapsed time resets when the controller reboots, while Nova's session continues. Nova now counts the session charge time itself (capability `energy-meter`).
**Migration**: Read `energy.session_charge_time_s` instead of `measurements.charge_time_s`.

### Requirement: State reports the lifetime energy
**Reason**: The controller's `$GU` total ignores the phase count and is no longer read periodically. Nova's meter replaces it (capability `energy-meter`).
**Migration**: Read `energy.total_wh` instead of `measurements.lifetime_energy_wh`, and `energy.session_wh` instead of `measurements.session_energy_wh`.
