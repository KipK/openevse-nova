## ADDED Requirements

### Requirement: Display text resource
`GET` and `PUT /api/v1/installer/display-text` SHALL read and store `display_text`: `controller`, `en` or `fr`, on the page Light and screen: without an open page they SHALL need an installer session. A `PUT` SHALL answer 200 with the stored document once it is stored, and apply without a restart. Another value SHALL answer 422 `invalid_field` with the field's name and change nothing.

#### Scenario: Stored and applied
- **WHEN** an installer session puts `fr`
- **THEN** the response is 200, `GET` returns `fr`, and the display changes to French without a restart

#### Scenario: Unknown language
- **WHEN** an installer session puts `de`
- **THEN** the response is 422 with field "display_text" and nothing changes

#### Scenario: Page protected, then open
- **WHEN** a client without a token reads and writes the resource, before and after the installer opens Light and screen
- **THEN** both answers are 401 before, and 200 after

#### Scenario: Not the kind of display
- **WHEN** the display text is changed
- **THEN** `installer/controller/display` returns the same document as before

## MODIFIED Requirements

### Requirement: LED resource
`GET` and `PUT /api/v1/installer/led` SHALL read and store `brightness_pct`, `rest_brightness_pct` and `rest_delay_s`, all three required, on the page Light and screen: without an open page they SHALL need an installer session. A `PUT` SHALL answer 200 with the stored document once it is stored, and apply without a restart. A value out of range SHALL answer 422 `invalid_field` with its name and change nothing.

#### Scenario: Stored and applied
- **WHEN** an installer session puts a brightness of 20 %, a rest brightness of 5 % and a delay of 120 s
- **THEN** the response is 200 with these values, `GET` returns them, and the LEDs change without a restart

#### Scenario: Out of range
- **WHEN** an installer session puts a brightness of 101 %, a rest brightness of 101 %, or a delay of 9 s or 3601 s
- **THEN** the response is 422 with field "brightness_pct", "rest_brightness_pct" or "rest_delay_s", and nothing changes

#### Scenario: Page protected, then open
- **WHEN** a client without a token reads and writes the resource, before and after the installer opens Light and screen
- **THEN** both answers are 401 before, and 200 after

#### Scenario: Storage failure
- **WHEN** the write fails
- **THEN** the response is 503 "storage_error" and the settings before stay in force

### Requirement: Open pages resource
`PUT /api/v1/installer/access` SHALL take `open_pages`, a list of names among `schedule`, `solar`, `shedding`, `vehicle`, `network`, `mqtt`, `measurements`, `energy`, `display` (the page Light and screen) and `firmware`, and `current_pin`. It SHALL answer 200 once stored. Any other name SHALL be refused with 422 "invalid_field" naming `open_pages`, and nothing stored.

#### Scenario: Two pages opened
- **WHEN** an installer session puts {"open_pages": ["schedule", "solar"], "current_pin": "482916"}
- **THEN** the response is 200, and after a restart both pages are still open

#### Scenario: Page that cannot be opened
- **WHEN** an installer session puts `open_pages` with "electrical", "safety" or "access"
- **THEN** the response is 422 with field "open_pages" and the choice is unchanged

#### Scenario: Storage failure
- **WHEN** the write fails
- **THEN** the response is 503 "storage_error" and the pages open before stay the only ones

### Requirement: State carries the installer resource revisions
The state SHALL include `installer.limits_rev`, `installer.system_rev`, `installer.shedding_rev` and `installer.solar_rev`, counters that start at 0 at boot and increase whenever the `GET /api/v1/installer/limits`, `.../system`, `.../shedding` or `.../solar` document would change, `system_rev` also when `.../voltage`, `.../host-names`, `.../led` or `.../display-text` would; a change counts as a state change for the stream. No stream message SHALL carry the fields named in the scenario below.

#### Scenario: Limits stored by another client
- **WHEN** an installer stores a new installer maximum
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.limits_rev` is higher than before, and no stream message contains `max_current_ma`

#### Scenario: Shedding stored by another client
- **WHEN** an installer stores new shedding settings
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.shedding_rev` is higher than before

#### Scenario: Installer data stays off the stream
- **WHEN** every kind of stream message is rendered with the installer resources at their widest
- **THEN** none contains the field `max_current_ma`, `phases`, `phases_defaulted`, `saved`, `apply_pending`, `nominal_voltage_mv`, `extra_host_names`, `wifi_psk_set`, `sntp_server`, `controller_total_wh`, `import_wh`, `import_allowed`, `current_limit_ma`, `refresh_delay_s`, `rise_filter_s`, `accepted_grid_power_w`, `hold_s`, `brightness_pct`, `rest_brightness_pct`, `rest_delay_s` or `display_text` (the `info` message keeps its own `hostname`, `phases` and station SSID)

#### Scenario: Shared refresh delay
- **WHEN** an installer stores solar settings with another refresh delay
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.solar_rev` and `installer.shedding_rev` are both higher than before

#### Scenario: LED settings stored by another client
- **WHEN** an installer stores another brightness, another rest brightness or another rest delay
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.system_rev` is higher than before

#### Scenario: Display text stored by another client
- **WHEN** an installer stores another display text
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.system_rev` is higher than before
