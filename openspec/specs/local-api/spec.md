# local-api Specification

## Purpose

Defines Nova's local HTTP and WebSocket API v1: the canonical state, the user charging commands, the event stream and the installer resources, with a published OpenAPI contract, explicit error codes and protection against cross-origin abuse.

## Requirements

### Requirement: Contract published as OpenAPI
The API SHALL be described by an OpenAPI 3.1 document in the repository. Every response body the API produces SHALL validate against the schema of its endpoint and status.

#### Scenario: Response matches the contract
- **WHEN** the host test suite produces the responses of every endpoint, including each error code
- **THEN** each body validates against `api/openapi.yaml`

### Requirement: State resource
`GET /api/v1/state` SHALL return the charger's canonical state: status, mode, user, installer, permitted and binding limits, closed gates, requested current, measurements with their age and staleness, the energy meter, resume delay, clock status, commissioning and PIN status, warnings, the settings revision and the last event sequence number.

#### Scenario: Requested, effective and measured current
- **WHEN** the user limit is 16000 mA, the cable cap 20000 mA and the controller reports 15800 mA
- **THEN** the state shows permanent_ma 16000, permitted_ma 16000 with binding "user", and a measured current_ma of 15800 with its age_ms

#### Scenario: Never-observed measurement
- **WHEN** no temperature reading was ever received
- **THEN** temperature_ddegc is null

### Requirement: Commands map one-to-one to charger commands
Each command endpoint SHALL submit exactly one charger command (mode, permanent limit, temporary limit, clear temporary limit, session limit, clear session limit, Boost, stop Boost, pause, resume) and SHALL return 200 with the settings revision when accepted. Handlers SHALL NOT apply limits, gates or timing rules themselves.

#### Scenario: User lowers the limit during a charge
- **WHEN** a client posts {"limit_ma": 10000} to /api/v1/commands/permanent-limit while charging at 16000 mA
- **THEN** the response is 200 with the new settings_rev and the next control frame sets 10 A

#### Scenario: Mode Off
- **WHEN** a client posts {"mode": "off"} to /api/v1/commands/mode
- **THEN** the response is 200 and the state reports mode "off" and status paused by "mode_off" once the controller confirms

### Requirement: Refusals use explicit codes
A refused command SHALL return 422 for out-of-range values with their bounds, and 409 for state conflicts (clock not set, mode Off, closed gate, controller disabled, solar option off, schedule off or in use, Boost not needed, too soon after a pause), with a machine-readable code and no change applied.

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

#### Scenario: Mode Scheduled with the schedule off
- **WHEN** a client posts {"mode": "scheduled"} while the schedule is off
- **THEN** the response is 409 with code "schedule_off" and the mode is unchanged

### Requirement: Requests are strict and bounded
The API SHALL refuse with 400 a body that is not valid JSON, has an unknown field or a wrong type; with 413 a body over 1024 bytes; and with 415 a write whose media type is not exactly application/json (an optional charset=utf-8 parameter allowed). No input SHALL cause a panic or unbounded memory use.

#### Scenario: Misspelled field
- **WHEN** a client posts {"limit_a": 10} to /api/v1/commands/permanent-limit
- **THEN** the response is 400 with code "invalid_body" and the limit is unchanged

#### Scenario: Look-alike media type
- **WHEN** a client posts a valid body with Content-Type "text/plain; application/json"
- **THEN** the response is 415 and nothing is applied

#### Scenario: Oversized body
- **WHEN** a client posts 2000 bytes to any endpoint
- **THEN** the response is 413 and nothing is applied

#### Scenario: Arbitrary request
- **WHEN** arbitrary method, path, header and body bytes are submitted
- **THEN** the API returns a status code without panic

#### Scenario: List that starts with a comma
- **WHEN** an installer puts a body with `"extra_host_names": [,"a"]`
- **THEN** the response is 400 with code "invalid_body" and nothing is stored

#### Scenario: Mode written as an object
- **WHEN** a client posts {"mode": {"off": null}} to /api/v1/commands/mode
- **THEN** the response is 400 with code "invalid_body" and the mode is unchanged

### Requirement: Core unavailability is reported honestly
If a command cannot be queued to the charger, the API SHALL return 503 "busy" and apply nothing. If no reply arrives within 1000 ms after queueing, it SHALL return 504 "outcome_unknown", and the contract SHALL tell clients to re-read the state before any retry. A command that got 504 SHALL NOT be applied later: the charger loop drops a queued command whose deadline has passed or whose request was cancelled, and a cancelled request SHALL NOT keep a command slot.

#### Scenario: Charger loop stalled
- **WHEN** a command is queued and the charger does not reply within 1000 ms
- **THEN** the response is 504 with code "outcome_unknown"

#### Scenario: Stalled command is never applied late
- **WHEN** a command got 504 because the charger loop stalled, and the loop then resumes
- **THEN** the loop drops that command and the state does not change because of it

#### Scenario: Cancelled requests do not block commands
- **WHEN** four command requests are cancelled by their clients while the charger loop is stalled, and the loop resumes
- **THEN** their commands are dropped unapplied and a following mode Off command is accepted

### Requirement: Cross-origin requests are refused
The API SHALL refuse with 403 any request whose Host, compared case-insensitively without port, is not an allowed host name or ends with a dot, and any request or WebSocket upgrade with an Origin other than http:// or https:// plus an allowed host name. It SHALL never send CORS headers.

#### Scenario: CSRF from another site
- **WHEN** a browser page from http://evil.example posts to /api/v1/commands/mode with Origin http://evil.example
- **THEN** the response is 403 with code "origin_rejected" and the mode is unchanged

#### Scenario: DNS rebinding
- **WHEN** a request arrives with Host evil.example resolved to the device address
- **THEN** the response is 403

#### Scenario: Host with a trailing dot
- **WHEN** a request arrives with Host "nova-a1b2c3.local."
- **THEN** the response is 403

#### Scenario: Non-browser client
- **WHEN** a request without an Origin header and with Host "NOVA-A1B2C3.local" posts a valid command
- **THEN** it is processed normally

#### Scenario: HTTPS origin from another site
- **WHEN** a request arrives with Host "nova-a1b2c3.local" and Origin "https://evil.example"
- **THEN** the response is 403

#### Scenario: Origin from an allowed name with a foreign scheme
- **WHEN** a request arrives with Host "nova-a1b2c3.local" and Origin "ftp://nova-a1b2c3.local"
- **THEN** the response is 403

### Requirement: Allowed host names
The allowed host names SHALL be exactly: the current IPv4 address of the network interface the request came through, the device's hostname, hostname.local, and the installer's extra host names, each matched exactly. No name SHALL be taken from the DHCP lease. The 64-byte name bound SHALL apply after the port is stripped. IPv6 literals SHALL be refused.

#### Scenario: Installer extra host name
- **WHEN** the stored extra host names contain "evse.example.org", Nova has restarted, and a request arrives with Host "evse.example.org" and Origin "https://evse.example.org"
- **THEN** it is processed normally

#### Scenario: Router name added as an extra host name
- **WHEN** the router registers Nova as "nova-a1b2c3.lan", and a request arrives with Host "nova-a1b2c3.lan" before and after the installer stores that name as an extra host name and Nova restarts
- **THEN** the first gets 403 and the second is processed normally

#### Scenario: Rebinding through a configured name is still refused for other names
- **WHEN** the extra host names are ["garage.example.org"], and requests arrive with Host "evil.lan", "nova-a1b2c3.lan", "nova-a1b2c3.example.org" or "x.garage.example.org"
- **THEN** each gets 403

#### Scenario: Longest name with a port
- **WHEN** a 64-byte extra host name is stored and a request arrives with Host set to that name followed by ":8443"
- **THEN** it is processed normally

#### Scenario: IPv6 literal
- **WHEN** a request arrives with Host "[fe80::1]"
- **THEN** the response is 403

### Requirement: Allowed host names apply on every interface and route
The same allowed host names SHALL apply on both network interfaces, to Host and Origin, on every route and on the WebSocket upgrade; the station's address SHALL not be allowed through the provisioning access point, nor the access point's address through the station.

#### Scenario: Access point address through the station
- **WHEN** the provisioning access point is up beside a connected station and a request arrives through the station with Host "192.168.4.1"
- **THEN** the response is 403 `origin_rejected`

### Requirement: Event stream starts with a snapshot
On every WebSocket connection to /api/v1/events, the first message SHALL be a complete state with its sequence number. Then Nova SHALL send each charger event with its sequence number, and a state when it changed, at most once per 1000 ms and at least every 30 s. States are display snapshots and may lag an event already sent.

#### Scenario: Client connects
- **WHEN** a client opens the event stream
- **THEN** the first message is {"type": "state"} with a seq equal to the last event sequence number

#### Scenario: Reconnect
- **WHEN** a client reconnects after a Nova restart
- **THEN** it receives a new complete state first

### Requirement: Missed events trigger a resync
A sequence gap SHALL be visible to clients. When a client's outbound queue of 8 messages overflows or it lags the event fan-out, Nova SHALL drop its queued messages and send a state marked resync before any further event.

#### Scenario: Slow client
- **WHEN** a client does not read and 20 events occur
- **THEN** its next message is a state with "resync": true, and other clients receive every event

#### Scenario: Charger queue overflow
- **WHEN** the charger drops events before the API drains them
- **THEN** clients see a seq gap and receive a state within 1000 ms

### Requirement: Bounded clients
Nova SHALL serve at most 4 long-lived clients in total (WebSocket clients and firmware uploads), at most 1 of them through the access point, and SHALL refuse a further upgrade with 503 "too_many_clients". Client text frames SHALL be ignored, except the console subscription messages `{"console":{…}}` and `{"console":null}` defined by the debug console, which change only what that connection is sent; a client frame over 125 bytes SHALL close that connection.

#### Scenario: Fourth client
- **WHEN** 3 clients are connected and a fourth requests an upgrade
- **THEN** it is accepted and the three others are unaffected

#### Scenario: Fifth client
- **WHEN** 4 clients are connected and a fifth requests an upgrade
- **THEN** it receives 503 and the four others are unaffected

#### Scenario: Other text frames
- **WHEN** a client sends a text frame that is not a console subscription message
- **THEN** it is ignored and the connection stays open

### Requirement: Additive versioning within v1
All routes SHALL be under /api/v1. Within v1, changes SHALL only add optional response fields, endpoints or enum values; a breaking change SHALL use a new path prefix. The info resource SHALL report the API version.

#### Scenario: Version reported
- **WHEN** a client reads /api/v1/info
- **THEN** api_version starts with "1."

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

### Requirement: The installer system PUT carries no Wi-Fi field
A PUT document to /api/v1/installer/system SHALL carry no Wi-Fi field: one that carries `wifi_ssid` or `wifi_psk` SHALL be refused with 400 "invalid_body", like any unknown field, and nothing SHALL be stored. The station network SHALL be set only through the Wi-Fi join.

#### Scenario: Wi-Fi fields refused
- **WHEN** an installer session PUTs a system document that carries `wifi_ssid` or `wifi_psk`
- **THEN** the response is 400 with code "invalid_body", the response contains no password, and nothing is stored

### Requirement: Extra host names are validated
PUT /api/v1/installer/host-names SHALL refuse with 400 more than 4 extra host names or one over 64 bytes, and with 422 "invalid_field" and field "extra_host_names" a well-typed name outside the configuration rule, storing nothing.

#### Scenario: Loopback extra host name
- **WHEN** an installer session PUTs extra_host_names ["localhost"]
- **THEN** the response is 422 with code "invalid_field" and field "extra_host_names", and nothing is stored

#### Scenario: Too many extra host names
- **WHEN** an installer session PUTs 5 extra host names
- **THEN** the response is 400 with code "invalid_body" and nothing is stored

### Requirement: Restart and factory reset
With an installer session, Nova SHALL restart on POST /api/v1/installer/restart. A factory reset requested over HTTP SHALL need the confirmation "factory-reset" and the current PIN, SHALL pause charging and wait up to 10000 ms for the controller to stop or the link to be down before erasing, and SHALL answer 202 before erasing.

#### Scenario: Unconfirmed factory reset
- **WHEN** an installer session posts {"current_pin": "482916"} to /api/v1/installer/factory-reset
- **THEN** the response is 400 and nothing is erased

#### Scenario: Factory reset during a charge
- **WHEN** a confirmed factory reset with the correct PIN arrives while charging
- **THEN** `$FS` is sent, the erase starts only after the controller reports it stopped charging, and the response is 202

#### Scenario: Pause not confirmed
- **WHEN** the controller still reports charging 10000 ms after the reset's pause
- **THEN** the response is 503 "pause_not_confirmed" and nothing is erased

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

### Requirement: State lists every current cap
The state SHALL include `limits.caps` with one member per cap source (`comms_loss`, `cable`, `controller_max`, `installer`, `user`, `load_shedding`, `solar`), each the mA that entered the minimum, stale-safe values included, or null when not active. The minimum of the non-null members SHALL equal `permitted_ma`, except while `vehicle_wake` is `short`: `permitted_ma` is then the lower of it and 8000, and `binding` still names the lowest cap.

#### Scenario: Cable below the user limit
- **WHEN** the cable rating is 13000 mA, the user limit 16000 mA and the installer maximum 32000 mA, link up, shedding disabled, mode Normal
- **THEN** `caps` has cable 13000, user 16000, installer 32000, `comms_loss` null, `load_shedding` null, `solar` null, and `permitted_ma` is 13000

#### Scenario: Caps agree with the permitted current
- **WHEN** any combination of cap inputs is resolved, without a short charge at plug-in
- **THEN** the minimum of the non-null caps equals `permitted_ma`

#### Scenario: Load shedding binds
- **WHEN** the load shedding cap is 11000 mA and every other cap is higher
- **THEN** `caps.load_shedding` is 11000, `binding` is `load_shedding` and `permitted_ma` is 11000

### Requirement: The event stream keeps idle clients informed
Nova SHALL send each WebSocket client a state at least every 5000 ms, changed or not, in addition to the existing rules.

#### Scenario: Idle charger
- **WHEN** nothing changes for 20 s
- **THEN** every connected client receives at least 4 state messages

### Requirement: Info reports the controller firmware and the network
`GET /api/v1/info` SHALL include `controller` with the controller firmware and RAPI version strings from its last version reading, or null before one; and `network` with the station's SSID, IPv4 address and RSSI in dBm when connected, else null, and the access point's SSID and client count while it is up, else null. It SHALL never include a password.

#### Scenario: Station connected, access point down
- **WHEN** the station is connected and the access point is down
- **THEN** `network.station` has the SSID, address and RSSI and `network.access_point` is null

### Requirement: Installer Wi-Fi scan
`POST /api/v1/installer/wifi-scan` with `{}` SHALL require an installer session and SHALL answer 200 with `networks`: at most 12 entries `{ssid, rssi_dbm, open}`, strongest first, one per SSID. It SHALL omit hidden networks and SSIDs that are not valid UTF-8 or contain a control character.

#### Scenario: Scan on a fresh unit
- **WHEN** an installer scans on a unit whose access point is up and no SSID is stored
- **THEN** the answer is 200 with the visible networks and nothing is stored

#### Scenario: Hostile SSID
- **WHEN** a nearby network broadcasts an SSID with a control character or invalid UTF-8
- **THEN** it is absent from the answer

#### Scenario: No session
- **WHEN** a scan is requested without an installer session
- **THEN** the answer is 401 and no scan starts

### Requirement: A busy or failed scan is refused without waiting
A scan request SHALL never wait for the radio owner: it SHALL be refused at once with 503 `busy` while another scan, a station connection attempt or a retry after a refused radio configuration runs, for 3 s after a completed scan, and for 10 s after a scan that timed out, and SHALL be answered within 6000 ms in every case. It SHALL answer 503 `scan_failed` when the radio reports an error, gives no result within 5000 ms, or gives a result less than 100 ms after the scan started.

#### Scenario: Scan during a connection attempt
- **WHEN** a scan is requested while the station is trying to connect, including an attempt that lasts its full 20 s
- **THEN** the answer is 503 `busy` without waiting for the attempt

#### Scenario: Two scans
- **WHEN** a second scan is requested while one runs
- **THEN** it answers 503 `busy` and the first completes

#### Scenario: Scans back to back
- **WHEN** a scan completes and another is requested 1 s later
- **THEN** the answer is 503 `busy`, and a scan requested 3 s after the first completed runs

#### Scenario: Scan after a timed-out scan
- **WHEN** a scan timed out and another scan is requested 3 s later
- **THEN** the answer is 503 `busy` without touching the radio, and a scan requested 10 s after the timeout runs

#### Scenario: Instant empty result
- **WHEN** the radio answers a scan with no network 0 ms after it started
- **THEN** the answer is 503 `scan_failed`, not an empty list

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
- **THEN** none contains the field `max_current_ma`, `phases`, `phases_defaulted`, `saved`, `apply_pending`, `nominal_voltage_mv`, `extra_host_names`, `wifi_psk_set`, `sntp_server`, `controller_total_wh`, `import_wh`, `import_allowed`, `current_limit_ma`, `refresh_delay_s`, `rise_filter_s`, `accepted_grid_power_w`, `hold_s`, `brightness_pct`, `rest_brightness_pct`, `rest_delay_s`, `display_text` or `off_at_rest` (the `info` message keeps its own `hostname`, `phases` and station SSID)

#### Scenario: Shared refresh delay
- **WHEN** an installer stores solar settings with another refresh delay
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.solar_rev` and `installer.shedding_rev` are both higher than before

#### Scenario: LED settings stored by another client
- **WHEN** an installer stores another brightness, another rest brightness or another rest delay
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.system_rev` is higher than before

#### Scenario: Display text stored by another client
- **WHEN** an installer stores another display text
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.system_rev` is higher than before

### Requirement: The event stream carries the unit information
The event stream SHALL send each client a message `{"type":"info","info":…}` holding the `GET /api/v1/info` document, right after the first state of every connection, and again when that document changes, at most once per 5000 ms per client.

#### Scenario: Information after connecting
- **WHEN** a client opens the event stream
- **THEN** its first message is a state and its second an `info` message

#### Scenario: Station signal changes
- **WHEN** the station RSSI changes every second for 20 s
- **THEN** each client receives at most one `info` message per 5000 ms, and the last one received holds a value read in the last 15 s

### Requirement: Wi-Fi join route
`POST /api/v1/installer/wifi-join` SHALL need an installer session, through the provisioning access point and through the station alike. It SHALL take `wifi_ssid` and an optional `wifi_psk`. It SHALL answer 202 with a new join number once the radio owner has taken the request. The answer SHALL never contain a password.

#### Scenario: Join accepted
- **WHEN** an installer session on the access point posts `{"wifi_ssid": "home", "wifi_psk": "correct horse"}`
- **THEN** the answer is 202 with a join number, and the answer contains no password

#### Scenario: Join accepted through the station
- **WHEN** an installer session on the owner's network posts a valid join request to Nova's station address
- **THEN** the answer is 202 with a join number, and it reaches the client before the station leaves its network

#### Scenario: No session
- **WHEN** a join request carries no installer session
- **THEN** the answer is 401 and no join starts

### Requirement: The Wi-Fi join route refuses while the radio is busy
The join route SHALL answer 503 `busy`, and start no join, while a scan, a join, a station attempt, the wait after a refused radio configuration or the cool-down after a failed scan runs, or when the radio owner has not taken the request within 2 s.

#### Scenario: Join while a scan runs
- **WHEN** a join request arrives while a Wi-Fi scan runs
- **THEN** the answer is 503 `busy` at once and no join starts

### Requirement: The Wi-Fi join body follows the configuration rules
The join route SHALL refuse with 422 "invalid_field", naming the field, an empty or invalid `wifi_ssid`, or a `wifi_psk` that is neither empty nor 8 to 63 printable ASCII characters, and SHALL start no join. An empty `wifi_psk` SHALL mean an open network.

#### Scenario: Invalid SSID
- **WHEN** a join request carries an empty `wifi_ssid`
- **THEN** the answer is 422 with code "invalid_field" and field "wifi_ssid", and no join starts

#### Scenario: Short password
- **WHEN** a join request carries a `wifi_psk` of 7 characters
- **THEN** the answer is 422 with code "invalid_field" and field "wifi_psk", the answer contains no password, and no join starts

### Requirement: The stored Wi-Fi password is reused only for the stored network
An absent `wifi_psk` SHALL keep the stored password and SHALL be accepted only when `wifi_ssid` equals the stored SSID at the moment the radio owner takes the request; for any other SSID the join route SHALL refuse it with 422 "invalid_field" and field `wifi_psk`, and start no join.

#### Scenario: Stored password kept only for the stored network
- **WHEN** a join request names an SSID other than the stored one and carries no `wifi_psk`
- **THEN** the answer is 422 with code "invalid_field" and field "wifi_psk", and no join starts

### Requirement: The info document reports the Wi-Fi join
`info.network.join` SHALL be null until a Wi-Fi join is requested in the current boot. It SHALL then carry the number of the latest join, its state (`joining`, `joined` or `failed`), and for a failure one reason among `not_found`, `wrong_password`, `no_address`, `not_saved` and `failed`. A join's outcome SHALL never be reported under another join's number.

#### Scenario: Outcome of a wrong password
- **WHEN** join 1 fails on a refused password
- **THEN** the info document shows join 1, state `failed`, reason `wrong_password`

#### Scenario: A later join
- **WHEN** join 1 failed and join 2 is accepted
- **THEN** every later info document shows join 2, state `joining`, until join 2 ends, and never join 2 with join 1's outcome

#### Scenario: Join succeeded
- **WHEN** a join succeeds
- **THEN** the info document shows that join, state `joined`, and `network.station` holds the new SSID and its IPv4 address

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
`GET /api/v1/installer/limits` SHALL return `phases` (1 or 3) and `phases_defaulted` (as the `config` capability defines it) with `max_current_ma`, and every PUT SHALL carry both values. A PUT without `phases` SHALL be refused with 400 "invalid_body". A PUT over an unreadable installer record before the image mark SHALL be refused with 409 "image_not_confirmed". Nothing is stored in either case.

#### Scenario: Read the limits
- **WHEN** an installer session reads the limits of a three-phase unit with a 32000 mA maximum
- **THEN** the answer holds `max_current_ma` 32000 and `phases` 3

#### Scenario: Three-phase before the image mark
- **WHEN** an installer session PUTs {"max_current_ma": 16000, "phases": 3} before the image mark, on a unit with a readable installer record
- **THEN** the response is 200, and 16000 mA and 3 phases are stored and applied

#### Scenario: Unreadable record before the image mark
- **WHEN** an installer session PUTs {"max_current_ma": 16000, "phases": 1} before the image mark, on a unit whose installer record is unreadable
- **THEN** the response is 409 "image_not_confirmed", and nothing is stored or queued

#### Scenario: Defaulted phase count
- **WHEN** the installer record is unreadable
- **THEN** the limits read `phases` 1 and `phases_defaulted` true

#### Scenario: PUT without a phase count on a commissioned unit
- **WHEN** an installer session PUTs {"max_current_ma": 16000} on a commissioned unit
- **THEN** the response is 400 with code "invalid_body" and the stored maximum and phase count are unchanged

### Requirement: MQTT status names its connection state and last error
The `status` of the installer MQTT resource SHALL give the connection state as one of `disabled`, `waiting_network`, `connecting`, `connected`, `backoff` or `yielded` (a firmware upload ended the session), and the last error as one of `dns`, `tcp`, `timeout`, `refused_auth`, `refused`, `protocol` or `no_memory`.

#### Scenario: Status during an upload
- **WHEN** an installer session reads the MQTT resource while a firmware upload runs
- **THEN** the connection state is `yielded`

### Requirement: State shows a firmware update hold
While a firmware update hold is in force, the state SHALL list `firmware_update` in `closed_gates`, and a resume command SHALL be answered 409 `gate_closed` listing it. The contract SHALL list the gate name `firmware_update`, the firmware upload's 409 code `charge_in_progress` and the console refusal reason `firmware_update`, without a change of `api_version`.

#### Scenario: State during a held upload
- **WHEN** a held Nova upload has received 400000 of 935312 B and another client reads `/api/v1/state`
- **THEN** `status` is `paused` with `paused_by` `gate`, `closed_gates` contains `firmware_update`, and `firmware_update.received_bytes` is 400000 or more

#### Scenario: Resume during a held upload
- **WHEN** a client posts to `/api/v1/commands/resume` while the update hold is in force
- **THEN** the response is 409 with code `gate_closed` listing `firmware_update`

#### Scenario: Contract carries the new names
- **WHEN** the host test suite renders the 409 `charge_in_progress` of the firmware route and a state with the gate `firmware_update` closed
- **THEN** both validate against `api/openapi.yaml`

### Requirement: State reports the effective voltage
The state SHALL report in `measurements.voltage_mv` the effective grid voltage used by the energy meter, never the controller's `$GG` voltage, and never null, and in `measurements.voltage_source` its source, `measured` or `nominal`. A measured voltage SHALL carry the age since its reading was received, and its age SHALL never make it stale. A nominal voltage SHALL carry `age_ms` 0. Either SHALL be `stale` only when the charger snapshot is older than its maximum age, as every measurement then is.

#### Scenario: Measured voltage
- **WHEN** the effective voltage is a measured 236400 mV received 42000 ms ago
- **THEN** `measurements.voltage_mv` is `{"value": 236400, "age_ms": 42000, "stale": false}` and `measurements.voltage_source` is `measured`

#### Scenario: Nominal voltage
- **WHEN** no usable voltage reading exists and the nominal voltage is 230000 mV
- **THEN** `measurements.voltage_mv` is `{"value": 230000, "age_ms": 0, "stale": false}` and `measurements.voltage_source` is `nominal`

#### Scenario: Voltage when Nova is stalled
- **WHEN** the effective voltage is a measured 236400 mV and the charger snapshot is older than its maximum age
- **THEN** `measurements.voltage_mv` is 236400 with `stale` true and `measurements.voltage_source` is `measured`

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
The state SHALL include `shedding`: `state` (`off`, `active`, `fallback`), the `fallback` in force or null, the `reason` (`no_source`, `input_missing`, `input_stale`, `input_error`, `waiting_readings`, `settings_unreadable`, `overrun_signal`, or null), the effective `power_limit_w` or null, and per input needed its `status` (`missing`, `waiting`, `live`, `stale`, `error`), `value_milli`, `age_ms`, and `retained` true when a retained value lowers the cap. The cap SHALL be in `limits.caps` only.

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

#### Scenario: Overrun signal on
- **WHEN** shedding is enabled, every needed input is live and the overrun signal is on
- **THEN** `shedding.state` is `active` and `reason` is `overrun_signal`, over HTTP, in the event stream and on the MQTT topic `shedding_reason`

#### Scenario: Wait after a pause by the overrun signal
- **WHEN** every needed input is live and the signal that paused the charge has gone off less than the rise filter time ago
- **THEN** `shedding.state` is `active`, `reason` is still `overrun_signal`, and it is null once the wait is over

#### Scenario: Overrun signal during a fallback
- **WHEN** the grid power input is stale, the fallback is `min` and the overrun signal is on
- **THEN** `shedding.state` is `fallback`, and `reason` is `input_stale` while the signal does not put the cap below the fallback, then `overrun_signal` from the pause until the signal's pause ends

#### Scenario: Overrun signal during the fallback stop
- **WHEN** the grid power input is stale, the fallback is `stop` and the overrun signal is on
- **THEN** `reason` is `input_stale`, because the fallback already pauses the charge

### Requirement: Installer measurements resource reports topics and readings
With an installer session, `GET /api/v1/installer/measurements` SHALL return `http_inputs`, the topic of each measurement (empty when not set), `use_retained`, `mqtt_state` (the connection state of the MQTT resource) and, in `readings`, per measurement the latest reading (`value_milli` or `error`, with `age_ms` and `retained`), or null when nothing arrived since the start or the last change of the MQTT settings. Without an installer session the request SHALL be refused.

#### Scenario: Reading shown with its age
- **WHEN** the L1 reading is 12000, received 3000 ms ago from a live message
- **THEN** the readings hold, for L1, `value_milli` 12000, `age_ms` 3000 and `retained` false

#### Scenario: Retained reading marked
- **WHEN** the L1 reading was stored from a retained message 3000 ms ago
- **THEN** the readings hold, for L1, `retained` true and `age_ms` 3000, and `use_retained` is true

#### Scenario: Dynamic power limit reading
- **WHEN** the dynamic power limit reading is a retained 4000000, received 5000 ms ago
- **THEN** the readings hold, for the dynamic power limit, `value_milli` 4000000, `age_ms` 5000 and `retained` true

#### Scenario: Measurements during an upload
- **WHEN** an installer session reads the measurements while a firmware upload runs, 20000 ms after the last L1 message
- **THEN** `mqtt_state` is `yielded` and the L1 reading has an `age_ms` of at least 20000

#### Scenario: Measurements without an installer session
- **WHEN** a client without an installer session reads or writes the measurements resource
- **THEN** the request is refused like the other installer routes, no topic is returned and nothing is stored

### Requirement: Installer measurements resource stores topics
With an installer session, `PUT /api/v1/installer/measurements` SHALL validate and store `http_inputs`, the topics and `use_retained` in one write, apply them without a restart, and answer the resource as stored. An empty topic SHALL clear it. An absent dynamic power limit topic SHALL keep the stored one, and an absent `use_retained` SHALL store false.

#### Scenario: Topic stored
- **WHEN** an installer session PUTs a new grid power topic
- **THEN** the response is 200 with that topic and every reading null, and the MQTT connection settings are unchanged

#### Scenario: Invalid topic
- **WHEN** an installer session PUTs an L1 topic containing `#`
- **THEN** the response is 422 `invalid_field` naming `grid_current_l1_topic`, and nothing is stored

#### Scenario: Topic omitted in a PUT
- **WHEN** a dynamic power limit topic is stored and an installer session PUTs measurements without that field
- **THEN** the stored dynamic power limit topic is unchanged, so a client that does not know the field never lifts a lowered limit

#### Scenario: Retained option omitted
- **WHEN** `use_retained` is stored true and an installer session PUTs measurements without a `use_retained` field
- **THEN** `use_retained` is stored false

#### Scenario: Measurements before the image mark
- **WHEN** an installer session PUTs measurements before the running image is marked valid
- **THEN** the response is 409 `image_not_confirmed` and nothing is stored

#### Scenario: Write failed
- **WHEN** the write of the settings fails
- **THEN** the response is the storage error, and the running topics and readings are unchanged

### Requirement: Installer MQTT resource reports the connection settings and status
With an installer session, `GET /api/v1/installer/mqtt` SHALL return the stored MQTT connection settings, including the `protocol` (`5` or `3.1.1`) and the options `home_assistant` and `accept_commands`, with the password reported only as `password_set`, and a `status` with the connection state, the last error and the dropped counts. It SHALL hold no measurement topic, no `use_retained` and no reading. Without an installer session the request SHALL be refused.

#### Scenario: Read with a password stored
- **WHEN** an installer session reads the MQTT resource with a password stored
- **THEN** the answer holds `password_set` true and no password bytes

#### Scenario: No installer session
- **WHEN** a client without an installer session reads the MQTT resource
- **THEN** the request is refused like the other installer routes and nothing about the settings is returned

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
While the sun decides, in mode Solar or Scheduled, `POST /api/v1/commands/resume` SHALL be accepted when only the solar cap closes the gate, and the state SHALL then report a pause by Nova with `below_minimum` closed.

#### Scenario: Resume at night
- **WHEN** the mode is Solar, a user pause older than 30 s is in force, `limits.caps.solar` is 0 and is the only cap under 6000, and a client posts resume
- **THEN** the response is 200, the state no longer reports a user pause, and `solar.state` is `waiting`

### Requirement: State reports solar charging
The state SHALL include `solar`: `enabled`; `state` (`off` while the sun does not decide, `waiting`, `following`, `holding`, `no_data`); `reason` in `no_data` (the reasons of `shedding`, and `option_off`), else null; `hold_left_ms` while the hold runs, in `holding` or `no_data`, else null; and, while the option is on, in every mode, the live `grid_power_w`, `battery_power_w` and `solar_power_w`, else null. The cap SHALL be in `limits.caps` only.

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

#### Scenario: Sun outside the slots
- **WHEN** the mode is Scheduled, the sun decides, the readings are live and the surplus is too small
- **THEN** `solar.state` is `waiting`, and it is `off` as soon as a Boost starts, or a slot with the goal not reached

#### Scenario: Sun in a slot with the goal reached
- **WHEN** the goal is reached in a slot, the sun option is on and the surplus allows 8 A
- **THEN** `in_slot` and `goal_reached` are true and `solar.state` is `following`

### Requirement: Session limit commands
`POST /api/v1/commands/session-limit` SHALL take exactly one of `duration_s`, `energy_wh`, `soc_pct`, `range_km` or `range_mi` and set the session limit. `POST /api/v1/commands/clear-session-limit` SHALL remove it, and SHALL succeed when there is none. Both SHALL need no installer session and SHALL answer 200 with the settings revision. A value out of range SHALL answer 422, `duration_out_of_range`, `energy_out_of_range`, `soc_out_of_range` or `range_out_of_range`, with its bounds.

#### Scenario: Ten kilowatt-hours
- **WHEN** a client posts {"energy_wh": 10000}
- **THEN** the response is 200 and the state shows a session limit of 10000 Wh with 0 Wh used

#### Scenario: Eighty percent
- **WHEN** a client posts {"soc_pct": 80} with the state of charge available
- **THEN** the response is 200 and the state shows a session limit of 80 %

#### Scenario: Both or neither
- **WHEN** a client posts {"duration_s": 7200, "energy_wh": 10000}, {"range_km": 200, "range_mi": 200}, or {}
- **THEN** the response is 400 with code "invalid_body" and the limit in force is unchanged

#### Scenario: Too much energy
- **WHEN** a client posts {"energy_wh": 250000}
- **THEN** the response is 422 with code "energy_out_of_range", min_wh 1000 and max_wh 200000

### Requirement: State reports the session limit
The state SHALL carry `session_limit`: `null`, or an object with `reached` and either `target_s` and `used_s`, `target_wh` and `used_wh`, `target_soc_pct`, `target_range_km` or `target_range_mi`. `used` SHALL never exceed the target. The gate SHALL be named `session_limit` wherever closed gates are listed.

#### Scenario: Half way
- **WHEN** a limit of 7200 s has 3600 s counted
- **THEN** the state holds {"target_s": 7200, "used_s": 3600, "reached": false}

#### Scenario: State of charge
- **WHEN** a limit of 80 % is in force and not reached
- **THEN** the state holds {"target_soc_pct": 80, "reached": false}

#### Scenario: Reached
- **WHEN** the limit is reached
- **THEN** `reached` is true, `paused_by` is `gate`, and the closed gates list `session_limit`

#### Scenario: Client that does not know it
- **WHEN** a client written before this change reads the state
- **THEN** every field it knew has the same name and meaning

### Requirement: Schedule resource
`GET` and `PUT /api/v1/schedule` SHALL read and store the whole schedule: `enabled`, `slots` (each `days`, a bit per day with Monday as 1, `start_minute`, `end_minute`), `sun_outside`, `goal_wh` or null, `random_start_min`, and `time_zone` or null. `GET` SHALL need no session, `PUT` only while Schedule is not an open page. A `PUT` SHALL apply at once and answer 200 with what is stored; an invalid field SHALL answer 422 `invalid_field` with its name, and change nothing.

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
- **WHEN** a client puts `enabled` false, no slot, `sun_outside` false, `goal_wh` null, `random_start_min` 0 and `time_zone` null in mode Off
- **THEN** the response is 200 and `GET` returns the same document

#### Scenario: Largest body
- **WHEN** a client puts 6 slots, a goal, a random start window and a zone with a name of 40 characters
- **THEN** the body fits in the 1024 bytes of a request

### Requirement: Mode Scheduled in the API
`POST /api/v1/commands/mode` SHALL accept `scheduled`, and SHALL answer 409 `schedule_off` while the schedule is off. The state SHALL report the mode `scheduled`, and the gate as `schedule` wherever closed gates are listed.

#### Scenario: Schedule off
- **WHEN** a client posts {"mode": "scheduled"} while the schedule is off
- **THEN** the response is 409 with code "schedule_off" and the mode is unchanged

### Requirement: Boost commands
`POST /api/v1/commands/boost` SHALL take `duration_s`, or null for until unplug, and start a Boost; `POST /api/v1/commands/stop-boost` SHALL end it, and SHALL succeed when none runs. Both SHALL need no installer session. Refusals SHALL be 422 `duration_out_of_range` with its bounds, 409 `mode_off`, 409 `gate_closed`, 409 `controller_disabled`, and 409 `boost_not_needed` in mode Normal.

#### Scenario: Two hours
- **WHEN** a client posts {"duration_s": 7200} in mode Solar
- **THEN** the response is 200 and the state holds `boost` with `left_s` 7200 or slightly less

#### Scenario: Until unplug
- **WHEN** a client posts {"duration_s": null} in mode Solar
- **THEN** the response is 200 and the state holds {"left_s": null} in `boost`

#### Scenario: Mode Normal
- **WHEN** a client posts a Boost in mode Normal
- **THEN** the response is 409 with code "boost_not_needed"

### Requirement: State reports the schedule and the Boost
The state SHALL carry `boost`, null without one and else its `left_s` (null until unplug), and `schedule` with `enabled`, `rev`, `in_slot`, `goal_reached`, and, in local minutes from Monday 00:00 of the present week, `now_minute` and `next_minute`, the next existing time at which `in_slot` changes (10080 or more in a later week). `in_slot` ignores the goal. It and both minutes SHALL be null while the schedule is off or the time or zone is unknown, `next_minute` also if slots cover the week.

#### Scenario: Waiting for the night
- **WHEN** it is Tuesday 19:00 local time and the only slot is every day 22:00 to 06:00
- **THEN** `in_slot` is false, `now_minute` is 2580 and `next_minute` is 2760

#### Scenario: Next change in the missing hour
- **WHEN** it is 01:59 in Paris on Sunday 28 March 2027 and the only slot is every day 02:10 to 02:50
- **THEN** `now_minute` is 8759 and `next_minute` is 10210, Monday 02:10

#### Scenario: Next change in the repeated hour
- **WHEN** it is 02:55 for the first time in Paris on Sunday 31 October 2027 and the only slot is Sunday 02:10 to 02:50
- **THEN** `now_minute` is 8815 and `next_minute` is 8770; at 02:55 for the second time it is 18850

#### Scenario: Slot that loses a week
- **WHEN** it is 02:55 in Paris on Sunday 21 March 2027 and the only slot is Sunday 02:10 to 02:50
- **THEN** `next_minute` is 28930, two weeks later

#### Scenario: Time unknown
- **WHEN** the mode is Scheduled and the clock is unset
- **THEN** the three fields are null, `clock.state` is `unset`, and the closed gates list `schedule`

#### Scenario: Client that does not know them
- **WHEN** a client written before this change reads the state
- **THEN** every field it knew has the same name and meaning

### Requirement: Omitted MQTT options keep their stored value
`PUT /api/v1/installer/mqtt` SHALL accept the optional booleans `home_assistant` and `accept_commands`, stored with the connection settings. When one is absent, its stored value SHALL be kept. `accept_commands` SHALL need no other option.

#### Scenario: Options omitted
- **WHEN** both options are on and a client PUTs the settings without them
- **THEN** both stay on

#### Scenario: Options stored
- **WHEN** an installer session PUTs `home_assistant` true and `accept_commands` false
- **THEN** the 200 answer holds these values, and Nova reconnects and publishes its announcements without the actions

#### Scenario: Commands without Home Assistant
- **WHEN** an installer session PUTs `home_assistant` false and `accept_commands` true
- **THEN** both are stored, commands are accepted, and nothing is announced to Home Assistant

### Requirement: MQTT status tells when commands are refused by the broker
The `status` of the installer MQTT resource SHALL hold `commands_refused`, true while a session is connected whose command topic the broker refused, or has not accepted within 10 s, and false otherwise.

#### Scenario: Access rules of the broker
- **WHEN** commands are accepted in the settings and the broker refuses the command topic
- **THEN** the status holds `state` `connected`, `last_error` `refused` and `commands_refused` true

#### Scenario: Rules corrected
- **WHEN** the broker accepts the command topic in the next session
- **THEN** `commands_refused` is false

### Requirement: A vehicle limit without its value is refused
A session limit by state of charge or range SHALL answer 409, `vehicle_value_unavailable`, while that value is not available in the unit of the request, except a reached limit asked again (`session-limits`).

#### Scenario: Value not available
- **WHEN** a client posts {"soc_pct": 80} and no state of charge is available
- **THEN** the response is 409 with code "vehicle_value_unavailable" and the limit in force is unchanged

### Requirement: State reports the vehicle values
The state SHALL carry `vehicle`: `null` without a vehicle source, otherwise an object with a member per configured source, `soc_pct`, `range_km` or `range_mi`, `charge_time_left_s`, `charge_limit_pct`, each a whole number rounded down or `null` when not available. `soc_age_s` and `range_age_s` SHALL come with the first two, `null` when the value is retained or not available.

#### Scenario: Two topics
- **WHEN** the state of charge and range topics are set in km, `62.4` arrived 30 s ago and nothing arrived on the range
- **THEN** the state holds {"soc_pct": 62, "range_km": null, "soc_age_s": 30, "range_age_s": null}

#### Scenario: No topic
- **WHEN** no vehicle source is set
- **THEN** `vehicle` is `null`

#### Scenario: Value lost
- **WHEN** the state of charge stops being available
- **THEN** every stream client receives, within 1000 ms, a state where `soc_pct` is `null`

#### Scenario: An HTTP source with MQTT off
- **WHEN** only SOC is configured by HTTP, no value has arrived and MQTT is off
- **THEN** the state and WebSocket both carry `{"soc_pct":null,"soc_age_s":null}` in `vehicle`

### Requirement: Time alone sends no vehicle state
An age that grows and a remaining charge time that elapses SHALL cause no stream message by themselves. The end of the remaining time, or a message that moves its expected end, SHALL.

#### Scenario: Charge with a remaining time
- **WHEN** the remaining time is 3600 s, no message arrives for 60 s and nothing else changes
- **THEN** the stream carries no state because of the vehicle values, and the next state sent holds 3600 s less the time elapsed

### Requirement: Installer vehicle resource
With an installer session, `GET /api/v1/installer/vehicle` SHALL return `http_inputs`, the four topics (empty when not set), `range_unit` (`km` or `mi`), `mqtt_state`, `readings` as in `installer/measurements`, and in `refused` the topics that the broker refused in this session. `PUT` SHALL validate and store `http_inputs`, the topics and the unit in one write, apply them without a restart, and answer the resource as stored. Without an installer session both SHALL be refused.

#### Scenario: Topics stored
- **WHEN** an installer puts a state of charge topic and the unit `mi`
- **THEN** the response holds them, Nova subscribes to the topic within 10 s, and they survive a restart

#### Scenario: Unreadable value
- **WHEN** `unavailable` arrives on the state of charge topic and the installer reads the resource
- **THEN** its reading holds the error `not_a_number` and its age

#### Scenario: Without a session
- **WHEN** a client without an installer session reads or stores the resource
- **THEN** it is refused, no topic is shown and nothing is stored

#### Scenario: Topic not valid
- **WHEN** an installer puts `car/#` as the range topic
- **THEN** the response is 422 `invalid_field` naming `range_topic`, and nothing is stored

#### Scenario: Refused by the broker
- **WHEN** the broker refuses the range topic
- **THEN** `refused` holds `range_topic` until the session ends, and `mqtt_state` is `connected`

#### Scenario: Too early or busy
- **WHEN** an installer puts topics before the running image is marked valid, or while an MQTT or vehicle store is under way
- **THEN** the response is 409 `image_not_confirmed`, or 503 `busy`, and nothing is stored

#### Scenario: Write failed
- **WHEN** the write fails
- **THEN** the response is 503 `storage_error`, and the topics and values in force are unchanged

### Requirement: Info reports the controller health
`GET /api/v1/info` and the `info` message SHALL include `controller.health` with `fault_counts` (`gfci`, `ground`, `stuck_relay`, or null until read) and `safety_checks` (one member per check: true, false or null when not reported). `controller` itself stays null until the version is read. A change SHALL send a new `info` message.

#### Scenario: Counter rises
- **WHEN** a missing ground is counted while a client is connected to the stream
- **THEN** an `info` message with the new count is sent

#### Scenario: Controller not read yet
- **WHEN** Nova has read the version of the controller but neither its counters nor its settings
- **THEN** `fault_counts` is null and every safety check is null

### Requirement: State reports the thermal reduction
The state SHALL include `limits.temperature_ma`: the current applied by the controller while the charge is reduced by temperature, otherwise null. It SHALL NOT be a member of `limits.caps`. The warnings SHALL include `temperature_limited` and `safety_check_disabled` while they are active.

#### Scenario: Reduced to 12 A
- **WHEN** the charge is reported as reduced to 12000 mA by temperature
- **THEN** `limits.temperature_ma` is 12000, `warnings` holds `temperature_limited`, and `permitted_ma` is unchanged

#### Scenario: Link lost while reduced
- **WHEN** the link goes down during a thermal reduction
- **THEN** `limits.temperature_ma` is null

#### Scenario: Core stalled while reduced
- **WHEN** the state is outdated because the core stopped publishing during a thermal reduction
- **THEN** `limits.temperature_ma` is null and `temperature_limited` is not in `warnings`

#### Scenario: Widest state
- **WHEN** every warning is active and every member has its widest value
- **THEN** the state is still sent whole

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

### Requirement: Info reports the open pages and the phase count
`GET /api/v1/info` and the `info` message SHALL include `open_pages`, the pages open now, and `phases`, 1 or 3, or null until the installer chose it. A change of either SHALL send a new `info` message.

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

### Requirement: Controller restart
`POST /api/v1/installer/controller/restart` SHALL restart the controller and answer 200 once it reports its start, or 504 "outcome_unknown" after 20 s. A refusal SHALL be 409 with "charge_in_progress", "vehicle_connected", "stuck_relay", "controller_state_unknown", "link_not_ready" or "too_soon", or 503 "busy" while another installer command, a firmware update, a factory reset or a restart of Nova is under way, and nothing SHALL be sent. It SHALL belong to the Firmware page.

#### Scenario: Restart from a fault
- **WHEN** the controller reports a failed self-test, no vehicle is plugged in and the restart is asked
- **THEN** the controller restarts and the response is 200, also when the self-test fails again

#### Scenario: During a charge
- **WHEN** the restart is asked while the relay is on
- **THEN** the response is 409 "charge_in_progress" and the charge goes on

#### Scenario: Ventilation asked
- **WHEN** the restart is asked in state 0x04
- **THEN** the response is 409 "vehicle_connected" and nothing is sent

#### Scenario: No answer
- **WHEN** the controller does not report a start within 20 s
- **THEN** the response is 504 "outcome_unknown" and the restart is not sent again

#### Scenario: Setting asked meanwhile
- **WHEN** a controller setting is put while a restart waits for the start of the controller
- **THEN** the response is 503 "busy" and nothing is written

#### Scenario: Open and protected page
- **WHEN** a client without a token asks for the restart, first while Firmware is open, then while it is not
- **THEN** the first request is processed and the second gets 401

### Requirement: Nova does not restart while the controller restarts
While a restart of the controller waits for its start, the restart of Nova, the factory reset and the upload of a firmware SHALL answer 503 "busy", and Nova SHALL NOT restart, erase or write anything for them. The upload SHALL answer the same while any other installer command can still be answered.

#### Scenario: Both restarts
- **WHEN** the restart of the controller was sent 3 s ago, its start is not reported yet, and the restart of Nova is asked
- **THEN** the response is 503 "busy" and Nova goes on

#### Scenario: Update or factory reset meanwhile
- **WHEN** the restart of the controller was sent 3 s ago, its start is not reported yet, and a firmware upload or a factory reset is asked
- **THEN** the response is 503 "busy", nothing is erased or written, and the same request is accepted once the controller has started

### Requirement: Random start window in the schedule resource
`random_start_min` SHALL be 0 to 60 and, like every member of the document, required: without it a `PUT` SHALL answer 400 `invalid_body` and change nothing.

#### Scenario: Random start stored
- **WHEN** a client puts a schedule with `random_start_min` 30
- **THEN** the response is 200, `GET` returns 30, and `schedule.rev` in the state has increased

#### Scenario: Random start too long
- **WHEN** a client puts `random_start_min` 61
- **THEN** the response is 422 with field "random_start_min" and the schedule is unchanged

#### Scenario: Random start left out
- **WHEN** a client puts a schedule without `random_start_min`
- **THEN** the response is 400 and the schedule, its window included, is unchanged

### Requirement: The state counts a random delay as outside the slot
During the random delay of a start, `schedule.in_slot` SHALL be false. Before the slot and during the delay, `schedule.next_minute` SHALL be the end of the delay.

#### Scenario: Waiting for a delayed start
- **WHEN** it is Tuesday 21:00 local time, the slot is every day 22:00 to 06:00 and the delay of this start is 17 min
- **THEN** `in_slot` is false and `next_minute` is 2777

#### Scenario: During the delay
- **WHEN** it is 22:05 the same evening, then 22:17
- **THEN** `in_slot` is false and `next_minute` 2777, then `in_slot` is true and `next_minute` 3240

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

### Requirement: Display text resource
`GET` and `PUT /api/v1/installer/display-text` SHALL read and store `display_text`: `controller`, `en` or `fr`, and `off_at_rest`, whether the display that Nova writes goes off at rest, on the page Light and screen: without an open page they SHALL need an installer session. A `PUT` SHALL answer 200 with the stored document once it is stored, and apply without a restart. Another value SHALL answer 422 `invalid_field` with the field's name and change nothing.

#### Scenario: Stored and applied
- **WHEN** an installer session puts `fr` with `off_at_rest` true
- **THEN** the response is 200, `GET` returns the same document, and the display changes to French without a restart

#### Scenario: Unknown language
- **WHEN** an installer session puts `de` with `off_at_rest` true
- **THEN** the response is 422 with field "display_text" and nothing changes

#### Scenario: Page protected, then open
- **WHEN** a client without a token reads and writes the resource, before and after the installer opens Light and screen
- **THEN** both answers are 401 before, and 200 after

#### Scenario: Not the kind of display
- **WHEN** the display text is changed
- **THEN** `installer/controller/display` returns the same document as before

#### Scenario: One field missing
- **WHEN** an installer session puts `display_text` alone
- **THEN** the response is 400 `invalid_body` and nothing changes

### Requirement: The session history is one read
`GET /api/v1/history` SHALL answer without login, under the usual Host and Origin checks, with `started_at_s` (UTC s, or null when unknown), `charge_time_s` and `energy_wh`: three lists of the same length, 0 to 50 values, newest session first. The answer SHALL come from memory, without a flash read. No route SHALL change the history, except the factory reset.

#### Scenario: Two sessions
- **WHEN** the newest session has no date, 75 s and 120 Wh, and the one before started at 1798459608 with 7510 s and 12400 Wh
- **THEN** the answer is `{"started_at_s":[null,1798459608],"charge_time_s":[75,7510],"energy_wh":[120,12400]}`

#### Scenario: No session
- **WHEN** no session was ever listed
- **THEN** the answer is 200 with three empty lists

#### Scenario: Largest answer
- **WHEN** 50 sessions hold the largest values
- **THEN** the answer fits in the ordinary reply buffer

#### Scenario: Other site or method
- **WHEN** a page of another origin reads the history, or a client sends DELETE to it
- **THEN** the answers are 403 `origin_rejected` and 405

#### Scenario: Session just ended
- **WHEN** a client reads the history after a state whose `energy.session_open` became false for a session of 5000 Wh
- **THEN** that session is the first of the answer

### Requirement: Access management
Under `/api/v1/installer/rfid`, GET SHALL return `required`, `remote_start`, reader status, record health, enrollment status and badge names. PUT SHALL set both flags. Free access SHALL clear remote start. POST to `/remove` SHALL remove by name. Enabling protection SHALL require a working reader and a badge. Removing the last badge while required SHALL be refused. Explicitly storing both flags off SHALL clear a damaged record.

#### Scenario: Missing prerequisites
- **WHEN** the installer tries to enable protection without a reader or without any badge, or removes the last required badge
- **THEN** Nova answers 409 and keeps the previous settings

#### Scenario: Recovery
- **WHEN** the reader fails and the installer sets both flags off
- **THEN** access becomes free once stored and a readable list is preserved

### Requirement: Adding a badge over the API
Under `/api/v1/installer/rfid`, POST to `/scan` with a name SHALL start one wait for a badge and POST to `/cancel` SHALL end it. GET SHALL report the wait, its seconds left and its last result: added, already known, expired, cancelled or failed. An invalid name SHALL give 400. A used name, a full list, a failed reader or a running wait SHALL give 409. An unconfirmed image SHALL refuse stores with 409 `image_not_confirmed`.

#### Scenario: Add one
- **WHEN** the page posts a valid unused name and a new badge is presented in time
- **THEN** GET reports it added and lists the name once, without its number

#### Scenario: Competing wait
- **WHEN** a second page posts a name while a wait runs, or a page posts a name already in the list
- **THEN** Nova answers 409 and stores nothing

#### Scenario: Store that fails
- **WHEN** a new badge is presented and its store fails
- **THEN** GET reports the addition as failed and the list is unchanged

### Requirement: Public access status
`GET /api/v1/state` SHALL report `rfid` as `off`, `waiting`, `granted`, `unknown_badge`, `reader_error` or `settings_error`, and `remote_start` as a boolean. `reader_error` SHALL appear only without a permission. A refused unknown badge SHALL replace `waiting` by `unknown_badge` for 5 s. The gate SHALL be `rfid` wherever closed gates are listed. HTTP and MQTT SHALL keep the existing Resume command and refusal codes.

#### Scenario: Unknown badge
- **WHEN** a stranger presents a badge outside enrollment while the car needs permission
- **THEN** the state shows `unknown_badge` for 5 s, then `waiting`, without exposing the number

#### Scenario: Anonymous Resume
- **WHEN** an anonymous client posts to `/api/v1/commands/resume` with only RFID closed and remote start off
- **THEN** Nova answers 409 `gate_closed` with `rfid` and keeps the gate closed

#### Scenario: Explicit opt-in
- **WHEN** remote start is enabled and an anonymous LAN client resumes a connected vehicle with no other impediment
- **THEN** the response is 200 and state shows `granted` without identifying anyone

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

### Requirement: Source selection in installer resources
On installer measurements and vehicle resources, `http_inputs` SHALL list the keys of `readings` supplied over HTTP, in the order of the resource. A PUT replaces that set when present, preserving it when omitted. The list SHALL contain unique reading names of that resource only. Each listed key SHALL have an empty topic. Any other key uses its nonempty MQTT topic or has no source. Selection SHALL work before a token is issued. No automatic failover is permitted.

#### Scenario: Different sources
- **WHEN** `http_inputs` contains `grid_power` and `grid_current_l1`, both topics are empty and the voltage topic is `meter/v`
- **THEN** both measurements accept HTTP, voltage accepts only MQTT and other empty rows are disabled

#### Scenario: Existing client
- **WHEN** a client omits `http_inputs` and leaves the topic of a selected HTTP input empty
- **THEN** that input remains on HTTP, including when its optional topic field is omitted

#### Scenario: Move to MQTT
- **WHEN** a vehicle PUT replaces `["soc"]` with `[]` and sets `soc_topic` to `car/battery`
- **THEN** the old SOC disappears and only the new topic can supply SOC

#### Scenario: Invalid list
- **WHEN** a client supplies an unknown or duplicate name, or a nonempty topic for a selected HTTP quantity after merging omitted fields
- **THEN** Nova answers 422 `invalid_field` naming `http_inputs` and leaves all settings and readings untouched

### Requirement: Diagnostics identify the source
Both resources SHALL report the latest HTTP sample using the existing `value_milli` or `error`, `age_ms` and `retained:false` shape. A report of null SHALL appear as the error `unavailable`. The reading itself SHALL be null before any report. Connection status and subscription refusals SHALL refer only to MQTT.

#### Scenario: No broker
- **WHEN** battery power comes by HTTP and the broker is disabled
- **THEN** the latest battery value and age are present, `mqtt_state` is `disabled` and there is no subscription failure for this quantity

### Requirement: Installer token management
GET /api/v1/installer/input-token SHALL return only `{"configured":true}` or `{"configured":false}`. POST to that path with `action` equal to `issue` or `revoke` and `current_pin` SHALL replace any token or remove it. Issue returns 200 with only `token` as 64 lower-case hex digits. Revocation returns 200 with `{"configured":false}`, including when absent. Access protection and PIN error precedence apply.

#### Scenario: Busy or failed write
- **WHEN** another mutation owns the writer or persistence fails with the previous record intact
- **THEN** the response is respectively 503 `busy` or 503 `storage_error`, no secret is returned and the previous token status holds; after a failed revocation the token is refused all the same until the next restart

#### Scenario: Forgotten token
- **WHEN** the installer issues a second token then checks status
- **THEN** the new secret appears only in the POST result and the GET reports only `configured` true

### Requirement: Caps and the permitted current are whole amperes
Every member of `limits.caps` and `permitted_ma`, in the state, in the `limit` event and over MQTT, SHALL be rounded down to whole amperes, which is all that the controller takes.

#### Scenario: Cap between two amperes
- **WHEN** the load shedding cap is 19921 mA and every other cap is higher
- **THEN** `caps.load_shedding` and `permitted_ma` are 19000, and so is the current asked of the controller

### Requirement: The state says what a cable that limits nothing carries
While a vehicle is connected, the controller reads the cable and the cable lowers nothing, the state SHALL give in `limits.cable_at_least_ma` the controller maximum, which the cable then carries at least. It SHALL be forgotten whenever the cable may have changed unseen: the link lost, or the controller in any state but B, C or asleep with the vehicle connected. Otherwise the member SHALL be absent. It SHALL NOT be a cap: `limits.caps.cable` stays null and `binding` does not change.

#### Scenario: Cable that limits nothing
- **WHEN** a 32 A cable is plugged with a vehicle, the cable detection is on and the controller maximum is 32 A
- **THEN** `cable_at_least_ma` is 32000 and `caps.cable` is null

#### Scenario: Weaker cable
- **WHEN** a 20 A cable is plugged under the same maximum while Nova runs
- **THEN** `caps.cable` is 20000 and `cable_at_least_ma` is absent

#### Scenario: Charge paused
- **WHEN** the charge is paused with the vehicle connected, and then the vehicle is unplugged
- **THEN** `cable_at_least_ma` stays during the pause and is absent after the unplug

#### Scenario: Pause seen late
- **WHEN** a 20 A cable is plugged and the message of the pause, or the link, is lost
- **THEN** `cable_at_least_ma` is absent during the pause

#### Scenario: Cable not read
- **WHEN** the cable detection is off
- **THEN** `cable_at_least_ma` is absent

### Requirement: Measurements resource carries the overrun signal
The installer measurements resource SHALL have `grid_overrun_topic`, `grid_overrun_delay_s` and the reading `grid_overrun`, by the rules of the other topics and readings, with `value_milli` 1000 for on and 0 for off. `http_inputs` SHALL accept `grid_overrun`, listed last. A PUT without one of the two fields SHALL keep the stored value; an empty topic SHALL clear it. A delay below 10 or above 60 SHALL be refused with 422 naming the field and its bounds.

#### Scenario: Client that does not know them
- **WHEN** a signal topic and a delay of 20 s are stored and an installer session PUTs measurements without these fields
- **THEN** both are kept

#### Scenario: Signal over HTTP
- **WHEN** an installer session PUTs `http_inputs` with `grid_overrun` and an empty `grid_overrun_topic`
- **THEN** the resource lists `grid_overrun` in `http_inputs`, and a report can set it

#### Scenario: Delay out of range
- **WHEN** an installer session PUTs `grid_overrun_delay_s` 9 or 61
- **THEN** the answer is 422 `invalid_field` naming `grid_overrun_delay_s` with 10 and 60, and nothing is stored

#### Scenario: Nine topics
- **WHEN** nine topics of 52 characters are stored beside short connection texts
- **THEN** the PUT body and the resource fit their buffers, and the widest state document is not longer than before this input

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
