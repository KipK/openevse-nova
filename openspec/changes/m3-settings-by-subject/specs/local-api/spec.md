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
`GET /api/v1/info` and the `info` message SHALL include `open_pages`, the pages open on the home network now, and `phases`, 1 or 3, or null until the installer chose it. A change of either SHALL send a new `info` message.

#### Scenario: Page opened by another client
- **WHEN** an installer opens Solar
- **THEN** every stream client receives, within 5000 ms, an `info` message whose `open_pages` holds "solar"

#### Scenario: No password yet
- **WHEN** the unit has no installer password
- **THEN** `open_pages` holds "schedule" alone

#### Scenario: Credentials lost
- **WHEN** the credentials record is unreadable
- **THEN** `open_pages` is empty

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

### Requirement: Extra host names resource
`GET` and `PUT /api/v1/installer/host-names` SHALL read and store `extra_host_names` alone, always with a session. The other settings of the system record SHALL be kept, and the answer SHALL say that a restart is required.

#### Scenario: Names stored
- **WHEN** an installer session puts {"extra_host_names": ["nova.lan", "evse.example.org"]}
- **THEN** the response has restart_required true, a following GET returns the same two names, and the host name, the voltage and the Wi-Fi network are unchanged

## MODIFIED Requirements

### Requirement: Installer system resource applies at restart
With an installer session, GET /api/v1/installer/system SHALL return hostname, the stored Wi-Fi SSID with its password reported only as set or not, and SNTP settings. PUT SHALL validate and store hostname and SNTP settings in one write, keep the stored Wi-Fi network, nominal voltage and extra host names, and report that a restart is required.

#### Scenario: Wi-Fi password kept
- **WHEN** an installer session PUTs a system document with another hostname
- **THEN** the stored Wi-Fi SSID and password are unchanged, the response has restart_required true and contains no password

#### Scenario: Extra host names stored
- **WHEN** the extra host names "nova.lan" and "evse.example.org" are stored and an installer session PUTs a system document with another hostname
- **THEN** the two names are kept, and a system document that carries `extra_host_names` is refused with 400 "invalid_body"

#### Scenario: PUT and join in either order
- **WHEN** a system PUT of another hostname and a successful Wi-Fi join are stored one after the other, in either order
- **THEN** the stored record holds the PUT's hostname and the join's SSID and password

### Requirement: Extra host names are validated
PUT /api/v1/installer/host-names SHALL refuse with 400 more than 4 extra host names or one over 64 bytes, and with 422 "invalid_field" and field "extra_host_names" a well-typed name outside the configuration rule, storing nothing.

#### Scenario: Loopback extra host name
- **WHEN** an installer session PUTs extra_host_names ["localhost"]
- **THEN** the response is 422 with code "invalid_field" and field "extra_host_names", and nothing is stored

#### Scenario: Too many extra host names
- **WHEN** an installer session PUTs 5 extra host names
- **THEN** the response is 400 with code "invalid_body" and nothing is stored

### Requirement: Installer MQTT resource stores the connection settings
With an installer session, `PUT /api/v1/installer/mqtt` SHALL validate and store the connection settings in one write and apply them without a restart. An absent `password` SHALL keep the stored one, a string SHALL replace it, an empty string SHALL clear it. A PUT that changes `host` or `port` while a password is stored SHALL be refused without `password`. A measurement topic or `use_retained` SHALL be refused as an invalid body. No response SHALL contain the password.

#### Scenario: Password kept
- **WHEN** an installer session PUTs settings with the same host and port, another client identifier and no `password` field
- **THEN** the stored password is unchanged and the response contains no password

#### Scenario: Another broker without the password
- **WHEN** a password is stored and settings with another host or another port are PUT without `password`, with a session or on an open MQTT page
- **THEN** the response is 422 `invalid_field` naming `password`, nothing is stored, and Nova opens no connection to that broker

#### Scenario: Another broker with a password
- **WHEN** settings with another host and a `password`, empty or not, are PUT
- **THEN** they are stored, and the password stored before is sent nowhere

#### Scenario: Kept password without a user
- **WHEN** a password is stored and an installer session PUTs settings with `user` empty and no `password` field
- **THEN** the response is 422 `invalid_field` naming `password`, and nothing is stored; clearing the user requires `"password": ""`

#### Scenario: Topics sent to the MQTT resource
- **WHEN** an installer session PUTs the MQTT resource with a `grid_power_topic` field
- **THEN** the response is 400 `invalid_body`, and nothing is stored

#### Scenario: Base topic above a stored topic
- **WHEN** the grid power topic `home/meter/power` is stored and an installer session PUTs the base topic `home/meter`
- **THEN** the response is 422 `invalid_field` naming `base_topic`, and nothing is stored

#### Scenario: Before the image mark
- **WHEN** an installer session PUTs MQTT settings before the running image is marked valid
- **THEN** the response is 409 `image_not_confirmed` and nothing is stored

### Requirement: State carries the installer resource revisions
The state SHALL include `installer.limits_rev`, `installer.system_rev`, `installer.shedding_rev` and `installer.solar_rev`, counters that start at 0 at boot and increase whenever the `GET /api/v1/installer/limits`, `.../system`, `.../shedding` or `.../solar` document would change, `system_rev` also when `.../voltage` or `.../host-names` would; a change counts as a state change for the stream. No stream message SHALL carry the fields of those documents named in the scenario below.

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
`GET` and `PUT /api/v1/schedule` SHALL read and store the whole schedule: `enabled`, `slots` (each `days`, a bit per day with Monday as 1, `start_minute`, `end_minute`), `sun_outside`, `goal_wh` or null, and `time_zone` or null. `GET` SHALL need no session, `PUT` only while Schedule is not an open page. A `PUT` SHALL apply at once and answer 200 with what is stored; an invalid field SHALL answer 422 `invalid_field` with its name, and change nothing.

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
