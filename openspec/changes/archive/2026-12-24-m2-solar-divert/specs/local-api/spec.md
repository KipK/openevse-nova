# Spec Delta

## ADDED Requirements

### Requirement: Mode Solar in the API
`POST /api/v1/commands/mode` SHALL accept `solar` beside `normal` and `off`, and the state SHALL report the mode as `solar`. `api_version` SHALL NOT change.

#### Scenario: Choose Solar
- **WHEN** the solar option is on and a client posts {"mode": "solar"}
- **THEN** the response is 200 with the new settings_rev and the state reports mode "solar"

### Requirement: Installer solar resource
With an installer session, `GET /api/v1/installer/solar` SHALL return `enabled`, `reference` (`grid` or `solar_power`), `accepted_grid_power_w`, `hold_s`, `battery` and `refresh_delay_s`, the last shared with `.../shedding`. `PUT` SHALL take the whole document, validate and store it in one write, and apply it without a restart. The refusals of the shedding resource SHALL apply (no session, `invalid_body`, `invalid_field`, `image_not_confirmed`, `limits_not_set`).

#### Scenario: Store and read back
- **WHEN** an installer session PUTs {"enabled": true, "reference": "grid", "accepted_grid_power_w": 0, "hold_s": 300, "battery": "none", "refresh_delay_s": 90}
- **THEN** the response is 200 and a following GET returns the same document

#### Scenario: Turned off in mode Solar
- **WHEN** the mode is Solar and an installer session PUTs `enabled` false
- **THEN** the response is 409 with code "solar_mode_active" and nothing is stored

#### Scenario: Invalid value
- **WHEN** an installer session PUTs `accepted_grid_power_w` 6000
- **THEN** the response is 422 `invalid_field` naming `accepted_grid_power_w`, and nothing is stored

#### Scenario: Before the image mark
- **WHEN** an installer session PUTs solar settings before the running image is marked valid
- **THEN** the response is 409 `image_not_confirmed` and nothing is stored

### Requirement: Measurements resource carries the solar topics
The installer measurements resource SHALL have `battery_power_topic` and `solar_power_topic`, with their readings, by the rules of the other topics. A PUT without one of these fields SHALL keep the stored topic; an empty topic SHALL clear it.

#### Scenario: Client that does not know them
- **WHEN** a battery power topic is stored and an installer session PUTs measurements without that field
- **THEN** the stored battery power topic is unchanged

### Requirement: Texts too long together are named as such
When the MQTT connection texts and the measurement topics are each valid but do not fit in storage together, a PUT of either resource SHALL be answered 422 `texts_too_long` with `over_bytes`, the number of bytes to remove. It SHALL name no field, and nothing SHALL be stored.

#### Scenario: Topics too long together
- **WHEN** host, client id, user, password and base topic are stored at their longest and an installer session PUTs eight topics of 52 characters
- **THEN** the response is 422 `texts_too_long` with `over_bytes` 96, and the stored topics and readings are unchanged

#### Scenario: Connection texts too long for the stored topics
- **WHEN** eight topics of 52 characters are stored and an installer session PUTs longer connection texts that no longer fit
- **THEN** the response is 422 `texts_too_long`, and the stored connection is unchanged

### Requirement: A resume waiting for sun is accepted in the API
In mode Solar, `POST /api/v1/commands/resume` SHALL be accepted when only the solar cap closes the gate, and the state SHALL then report a pause by Nova with `below_minimum` closed.

#### Scenario: Resume at night
- **WHEN** the mode is Solar, a user pause older than 30 s is in force, `limits.caps.solar` is 0 and is the only cap under 6000, and a client posts resume
- **THEN** the response is 200, the state no longer reports a user pause, and `solar.state` is `waiting`

### Requirement: State reports solar charging
The state SHALL include `solar`: `enabled`; `state` (`off` outside mode Solar, `waiting`, `following`, `holding`, `no_data`); `reason` in `no_data` (the reasons of `shedding`, and `option_off`), else null; `hold_left_ms` while the hold runs, in `holding` or `no_data`, else null; and, while the option is on, in every mode, the live `grid_power_w`, `battery_power_w` and `solar_power_w`, else null. The cap SHALL be in `limits.caps` only.

#### Scenario: Holding
- **WHEN** the mode is Solar and Nova has held 6 A for 60 s of a 300 s hold
- **THEN** `solar.state` is `holding`, `hold_left_ms` is about 240000 and `limits.caps.solar` is 6000

#### Scenario: Meter lost during a charge
- **WHEN** the grid power becomes stale during a solar charge with a hold of 300 s
- **THEN** `solar.state` is `no_data` with reason `input_stale` at once, `hold_left_ms` counts down from 300000 and `limits.caps.solar` is 6000

#### Scenario: Waiting for sun
- **WHEN** the mode is Solar, the readings are live and the surplus is too small
- **THEN** `solar.state` is `waiting`, `limits.caps.solar` is 0 and `closed_gates` contains `below_minimum`

#### Scenario: Check of the sign in mode Normal
- **WHEN** the option is on, the mode is Normal and the grid power is live at -1200000
- **THEN** `solar.state` is `off` and `solar.grid_power_w` is -1200

#### Scenario: Contract carries the new names
- **WHEN** the host test suite renders the widest state in mode Solar
- **THEN** it fits the state buffer and validates against `api/openapi.yaml`

## MODIFIED Requirements

### Requirement: Refusals use explicit codes
A refused command SHALL return 422 for out-of-range values with their bounds, and 409 for state conflicts (clock not set, mode Off, closed gate, controller disabled, solar option off, too soon after a pause), with a machine-readable code and no change applied.

#### Scenario: Limit above the installer maximum
- **WHEN** a client posts {"limit_ma": 40000} with an installer maximum of 32000 mA
- **THEN** the response is 422 with code "limit_out_of_range", min_ma 6000 and max_ma 32000

#### Scenario: Temporary limit without a clock
- **WHEN** a client posts a temporary limit while the clock is unset
- **THEN** the response is 409 with code "clock_not_set"

#### Scenario: Resume with a closed gate
- **WHEN** a client posts to /api/v1/commands/resume while the heartbeat gate is closed
- **THEN** the response is 409 with code "gate_closed" listing "heartbeat_unavailable"

#### Scenario: Resume too soon after a pause
- **WHEN** a client posts pause, then resume 10 s later, with every gate open
- **THEN** the resume gets 409 with code "too_soon" and retry_after_s 20, and no `$FE` is sent

#### Scenario: Mode Solar with the option off
- **WHEN** a client posts {"mode": "solar"} while the solar option is off
- **THEN** the response is 409 with code "solar_off" and the mode is unchanged

### Requirement: State lists every current cap
The state SHALL include `limits.caps` with one member per cap source (`comms_loss`, `cable`, `controller_max`, `installer`, `user`, `load_shedding`, `solar`), each the value in mA that entered the minimum, stale-safe values included, or null when that cap is not active. The minimum of the non-null members SHALL equal `permitted_ma`.

#### Scenario: Cable below the user limit
- **WHEN** the cable rating is 13000 mA, the user limit 16000 mA and the installer maximum 32000 mA, link up, shedding disabled, mode Normal
- **THEN** `caps` has cable 13000, user 16000, installer 32000, `comms_loss` null, `load_shedding` null, `solar` null, and `permitted_ma` is 13000

#### Scenario: Caps agree with the permitted current
- **WHEN** any combination of cap inputs is resolved
- **THEN** the minimum of the non-null caps equals `permitted_ma`

#### Scenario: Load shedding binds
- **WHEN** the load shedding cap is 11000 mA and every other cap is higher
- **THEN** `caps.load_shedding` is 11000, `binding` is `load_shedding` and `permitted_ma` is 11000

### Requirement: State carries the installer resource revisions
The state SHALL include `installer.limits_rev`, `installer.system_rev`, `installer.shedding_rev` and `installer.solar_rev`, counters that start at 0 at boot and increase whenever the `GET /api/v1/installer/limits`, `.../system`, `.../shedding` or `.../solar` document would change; a change counts as a state change for the stream. No stream message SHALL carry the fields of those documents named in the scenario below.

#### Scenario: Limits stored by another client
- **WHEN** an installer stores a new installer maximum
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.limits_rev` is higher than before, and no stream message contains `max_current_ma`

#### Scenario: Shedding stored by another client
- **WHEN** an installer stores new shedding settings
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.shedding_rev` is higher than before

#### Scenario: Installer data stays off the stream
- **WHEN** every kind of stream message is rendered with the installer resources at their widest
- **THEN** none contains the field `max_current_ma`, `phases`, `phases_defaulted`, `saved`, `apply_pending`, `nominal_voltage_mv`, `extra_host_names`, `wifi_psk_set`, `sntp_server`, `controller_total_wh`, `import_wh`, `import_allowed`, `current_limit_ma`, `refresh_delay_s`, `rise_filter_s`, `accepted_grid_power_w` or `hold_s` (the `info` message keeps its own `hostname` and station SSID)

#### Scenario: Shared refresh delay
- **WHEN** an installer stores solar settings with another refresh delay
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.solar_rev` and `installer.shedding_rev` are both higher than before
