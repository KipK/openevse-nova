# Spec Delta

## MODIFIED Requirements

### Requirement: State lists every current cap
The state SHALL include `limits.caps` with one member per cap source (`comms_loss`, `cable`, `controller_max`, `installer`, `user`, `load_shedding`), each the value in mA that entered the minimum, stale-safe values included, or null when that cap is not active. The minimum of the non-null members SHALL equal `permitted_ma`.

#### Scenario: Cable below the user limit
- **WHEN** the cable rating is 13000 mA, the user limit 16000 mA and the installer maximum 32000 mA, link up, shedding disabled
- **THEN** `caps` has cable 13000, user 16000, installer 32000, `comms_loss` null, `load_shedding` null, and `permitted_ma` is 13000

#### Scenario: Caps agree with the permitted current
- **WHEN** any combination of cap inputs is resolved
- **THEN** the minimum of the non-null caps equals `permitted_ma`

#### Scenario: Load shedding binds
- **WHEN** the load shedding cap is 11000 mA and every other cap is higher
- **THEN** `caps.load_shedding` is 11000, `binding` is `load_shedding` and `permitted_ma` is 11000

### Requirement: State carries the installer resource revisions
The state SHALL include `installer.limits_rev`, `installer.system_rev` and `installer.shedding_rev`, counters that start at 0 at boot and increase whenever the `GET /api/v1/installer/limits`, `.../system` or `.../shedding` document would change; a change counts as a state change for the stream. No stream message SHALL carry the fields of those documents named in the scenario below.

#### Scenario: Limits stored by another client
- **WHEN** an installer stores a new installer maximum
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.limits_rev` is higher than before, and no stream message contains `max_current_ma`

#### Scenario: Shedding stored by another client
- **WHEN** an installer stores new shedding settings
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.shedding_rev` is higher than before

#### Scenario: Installer data stays off the stream
- **WHEN** every kind of stream message is rendered with the installer resources at their widest
- **THEN** none contains the field `max_current_ma`, `phases`, `phases_defaulted`, `saved`, `apply_pending`, `nominal_voltage_mv`, `extra_host_names`, `wifi_psk_set`, `sntp_server`, `controller_total_wh`, `import_wh`, `import_allowed`, `current_limit_ma`, `refresh_delay_s` or `rise_filter_s` (the `info` message keeps its own `hostname` and station SSID)

## ADDED Requirements

### Requirement: Installer MQTT resource reports the dynamic power limit
The installer MQTT resource SHALL include the dynamic power limit topic in its settings, accept it in PUT (an absent field keeps the stored topic, an empty string clears it), and report its latest reading in the status like the other quantities.

#### Scenario: Dynamic power limit reading
- **WHEN** the dynamic power limit reading is a retained 4000000, received 5000 ms ago
- **THEN** the status holds, for the dynamic power limit, `value_milli` 4000000, `age_ms` 5000 and `retained` true

#### Scenario: Topic omitted in a PUT
- **WHEN** a dynamic power limit topic is stored and an installer session PUTs MQTT settings without that field
- **THEN** the stored dynamic power limit topic is unchanged, so a client that does not know the field never lifts a lowered limit

### Requirement: Installer shedding resource
With an installer session, `GET /api/v1/installer/shedding` SHALL return the stored shedding settings: `enabled`, `power_limit_w` and `current_limit_ma` (null when not set), `refresh_delay_s`, `fallback` (`stop` or `min`) and `rise_filter_s`. `PUT` SHALL take the whole document, validate and store it in one write, and apply it without a restart.

#### Scenario: Store and read back
- **WHEN** an installer session PUTs {"enabled": true, "power_limit_w": 9000, "current_limit_ma": null, "refresh_delay_s": 60, "fallback": "stop", "rise_filter_s": 60}
- **THEN** the response is 200 and a following GET returns the same document

#### Scenario: Missing field
- **WHEN** an installer session PUTs a shedding document without `fallback`
- **THEN** the response is 400 `invalid_body` and nothing is stored

#### Scenario: Invalid value
- **WHEN** an installer session PUTs a refresh delay of 2 s
- **THEN** the response is 422 `invalid_field` naming `refresh_delay_s`, and nothing is stored

#### Scenario: Before the image mark
- **WHEN** an installer session PUTs shedding settings before the running image is marked valid
- **THEN** the response is 409 `image_not_confirmed` and nothing is stored

#### Scenario: No installer limits yet
- **WHEN** an installer session PUTs shedding settings on a unit with no installer maximum
- **THEN** the response is 409 `limits_not_set` and nothing is stored

#### Scenario: No chosen phase count yet
- **WHEN** an installer session PUTs shedding settings while the installer limits read `phases_defaulted` true
- **THEN** the response is 409 `limits_not_set` and nothing is stored

#### Scenario: No installer session
- **WHEN** a client without an installer session reads or writes the shedding resource
- **THEN** the request is refused like the other installer routes

### Requirement: State reports load shedding
The state SHALL include `shedding`: `state` (`off`, `active`, `fallback`), the `fallback` in force or null, the `reason` (`no_source`, `input_missing`, `input_stale`, `input_error`, `waiting_readings`, `settings_unreadable`, or null), the effective `power_limit_w` or null, and per input needed its `status` (`missing`, `waiting`, `live`, `stale`, `error`), `value_milli`, `age_ms`, and `retained` true when a retained value lowers the cap. The cap SHALL be in `limits.caps` only.

#### Scenario: Active with a live meter
- **WHEN** shedding is enabled with a power limit, grid power is live at 3000 W received 2000 ms ago, and the cap is 25000 mA
- **THEN** `shedding.state` is `active`, `limits.caps.load_shedding` is 25000 and the grid power input is `live` with `value_milli` 3000000 and `age_ms` 2000

#### Scenario: Fallback after the feed stopped
- **WHEN** the grid power feed stopped 70000 ms ago with a 60 s refresh delay and the fallback `stop`
- **THEN** `shedding.state` is `fallback`, `fallback` is `stop`, `reason` is `input_stale`, the grid power input is `stale`, `limits.caps.load_shedding` is 0, `binding` is `load_shedding` and `closed_gates` contains `below_minimum`

#### Scenario: Shedding disabled
- **WHEN** shedding is disabled
- **THEN** `shedding.state` is `off` and `limits.caps.load_shedding` is null

#### Scenario: Contract carries the new names
- **WHEN** the host test suite renders a state with shedding in fallback and binding
- **THEN** it validates against `api/openapi.yaml` without a change of `api_version`
