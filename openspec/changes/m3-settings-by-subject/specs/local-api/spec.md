## ADDED Requirements

### Requirement: Open pages resource
`PUT /api/v1/installer/access` SHALL take `open_pages`, a list of names among `schedule`, `solar`, `shedding`, `vehicle`, `network`, `mqtt`, `measurements`, `energy` and `firmware`, and `current_pin`. It SHALL answer 200 once stored. Any other name SHALL be refused with 422 "invalid_field" naming `open_pages`, and nothing stored.

#### Scenario: Two pages opened
- **WHEN** an installer session puts {"open_pages": ["schedule", "solar"], "current_pin": "482916"}
- **THEN** the response is 200, and after a restart both pages are still open

#### Scenario: Page that cannot be opened
- **WHEN** an installer session puts `open_pages` with "electrical", "safety" or "access"
- **THEN** the response is 422 with field "open_pages" and the choice is unchanged

#### Scenario: Storage failure
- **WHEN** the write fails
- **THEN** the response is 503 "storage_error" and the pages open before stay the only ones

### Requirement: Info reports the open pages and the phase count
`GET /api/v1/info` and the `info` message SHALL include `open_pages`, the stored choice, and `phases`, 1 or 3, or null until the installer chose it. A change of either SHALL send a new `info` message.

#### Scenario: Page opened by another client
- **WHEN** an installer opens Solar
- **THEN** every stream client receives, within 5000 ms, an `info` message whose `open_pages` holds "solar"

#### Scenario: Phases never chosen
- **WHEN** the phase count is the default one
- **THEN** `phases` is null

### Requirement: Installer voltage resource
`GET` and `PUT /api/v1/installer/voltage` SHALL read and store `nominal_voltage_mv` alone, with a session. The other settings of the system record SHALL be kept, and the answer SHALL say that a restart is required.

#### Scenario: Voltage stored
- **WHEN** an installer session puts {"nominal_voltage_mv": 240000}
- **THEN** the response has restart_required true, and the host name and the Wi-Fi network are unchanged

#### Scenario: Out of range
- **WHEN** an installer session puts a voltage outside the accepted range
- **THEN** the response is 422 with field "nominal_voltage_mv" and nothing is stored

### Requirement: Controller restart
`POST /api/v1/installer/controller/restart` SHALL restart the controller and answer 200 once it reports its start, or 504 "outcome_unknown" after 20 s. A refusal SHALL be 409 with "charge_in_progress", "vehicle_connected", "stuck_relay", "controller_state_unknown", "link_not_ready", "update_in_progress" or "too_soon", or 503 "busy", and nothing SHALL be sent.

#### Scenario: Restart from a fault
- **WHEN** the controller reports a failed self-test, no vehicle is plugged in and the restart is asked
- **THEN** the controller restarts and the response is 200, also when the self-test fails again

#### Scenario: During a charge
- **WHEN** the restart is asked while the relay is on
- **THEN** the response is 409 "charge_in_progress" and the charge goes on

#### Scenario: No answer
- **WHEN** the controller does not report a start within 20 s
- **THEN** the response is 504 "outcome_unknown" and the restart is not sent again

## MODIFIED Requirements

### Requirement: Installer system resource applies at restart
With an installer session, GET /api/v1/installer/system SHALL return hostname, extra host names, the stored Wi-Fi SSID with its password reported only as set or not, and SNTP settings. PUT SHALL validate and store hostname, extra host names and SNTP settings in one write, keep the extra host names when their field is absent, keep the stored Wi-Fi network and nominal voltage, and report that a restart is required.

#### Scenario: Wi-Fi password kept
- **WHEN** an installer session PUTs a system document with another hostname
- **THEN** the stored Wi-Fi SSID and password are unchanged, the response has restart_required true and contains no password

#### Scenario: Extra host names stored
- **WHEN** an installer session PUTs a system document with extra_host_names ["nova.lan", "evse.example.org"]
- **THEN** the response has restart_required true and a following GET returns the same two names

#### Scenario: PUT and join in either order
- **WHEN** a system PUT of another hostname and a successful Wi-Fi join are stored one after the other, in either order
- **THEN** the stored record holds the PUT's hostname and the join's SSID and password

### Requirement: State carries the installer resource revisions
The state SHALL include `installer.limits_rev`, `installer.system_rev`, `installer.shedding_rev` and `installer.solar_rev`, counters that start at 0 at boot and increase whenever the `GET /api/v1/installer/limits`, `.../system`, `.../shedding` or `.../solar` document would change, `system_rev` also when `.../voltage` would; a change counts as a state change for the stream. No stream message SHALL carry the fields of those documents named in the scenario below.

#### Scenario: Limits stored by another client
- **WHEN** an installer stores a new installer maximum
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.limits_rev` is higher than before, and no stream message contains `max_current_ma`

#### Scenario: Shedding stored by another client
- **WHEN** an installer stores new shedding settings
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.shedding_rev` is higher than before

#### Scenario: Installer data stays off the stream
- **WHEN** every kind of stream message is rendered with the installer resources at their widest
- **THEN** none contains the field `max_current_ma`, `phases`, `phases_defaulted`, `saved`, `apply_pending`, `nominal_voltage_mv`, `extra_host_names`, `wifi_psk_set`, `sntp_server`, `controller_total_wh`, `import_wh`, `import_allowed`, `current_limit_ma`, `refresh_delay_s`, `rise_filter_s`, `accepted_grid_power_w` or `hold_s` (the `info` message keeps its own `hostname`, `phases` and station SSID)

#### Scenario: Shared refresh delay
- **WHEN** an installer stores solar settings with another refresh delay
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.solar_rev` and `installer.shedding_rev` are both higher than before

### Requirement: Schedule resource
`GET` and `PUT /api/v1/schedule` SHALL read and store the whole schedule: `enabled`, `slots` (each `days`, a bit per day with Monday as 1, `start_minute`, `end_minute`), `sun_outside`, `goal_wh` or null, and `time_zone` or null. Both SHALL need an installer session only while Schedule is not an open page. A `PUT` SHALL apply at once and answer 200 with what is stored; an invalid field SHALL answer 422 `invalid_field` with its name, and change nothing.

#### Scenario: Two slots
- **WHEN** a client puts two slots, a goal of 15000 Wh and the zone of Paris
- **THEN** the response is 200, `GET` returns the same document, and `schedule.rev` in the state has increased

#### Scenario: Seventh slot
- **WHEN** a client puts 7 slots
- **THEN** the response is 422 with field "slots" and the schedule is unchanged

#### Scenario: On without a time zone
- **WHEN** a client puts `enabled` true with `time_zone` null
- **THEN** the response is 422 with field "time_zone"

#### Scenario: Turned off in mode Scheduled
- **WHEN** the mode is Scheduled and a client puts `enabled` false
- **THEN** the response is 409 with code "schedule_mode_active" and nothing changes

#### Scenario: Cleared
- **WHEN** a client puts `enabled` false, no slot, `sun_outside` false, `goal_wh` null and `time_zone` null in mode Off
- **THEN** the response is 200 and `GET` returns the same document

#### Scenario: Largest body
- **WHEN** a client puts 6 slots, a goal and a zone with a name of 40 characters
- **THEN** the body fits in the 1024 bytes of a request
