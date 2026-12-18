# Spec Delta

## MODIFIED Requirements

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

## ADDED Requirements

### Requirement: State reports the session charging time
The state SHALL include `measurements.charge_time_s`, the controller's accumulated time with the relay closed in the current plug-in session from its last status reading, as a measurement with its age and stale flag, or null when never observed. It SHALL add no controller request.

#### Scenario: Charging for 1 h 42
- **WHEN** the controller's last status reading reports 6120 s of elapsed charge time
- **THEN** `measurements.charge_time_s.value` is 6120 with the age of that reading

#### Scenario: Link down
- **WHEN** the link goes down
- **THEN** `charge_time_s` keeps its last value and becomes stale like the status reading

### Requirement: State reports the lifetime energy
The state SHALL include `measurements.lifetime_energy_wh`, the controller's lifetime energy total in Wh from its last energy reading, as a measurement with its age and stale flag, or null when never observed.

#### Scenario: Energy reading received
- **WHEN** the controller's energy reading reports a lifetime total of 1235000 Wh
- **THEN** `measurements.lifetime_energy_wh.value` is 1235000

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
- **THEN** `vehicle_connected` is null and `charge_time_s` and `lifetime_energy_wh` are marked stale

### Requirement: State lists every current cap
The state SHALL include `limits.caps` with one member per cap source (`comms_loss`, `cable`, `controller_max`, `installer`, `user`), each the value in mA that entered the minimum, stale-safe values included, or null when that cap is not active. The minimum of the non-null members SHALL equal `permitted_ma`.

#### Scenario: Cable below the user limit
- **WHEN** the cable rating is 13000 mA, the user limit 16000 mA and the installer maximum 32000 mA, link up
- **THEN** `caps` has cable 13000, user 16000, installer 32000, `comms_loss` null, and `permitted_ma` is 13000

#### Scenario: Caps agree with the permitted current
- **WHEN** any combination of cap inputs is resolved
- **THEN** the minimum of the non-null caps equals `permitted_ma`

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
The state SHALL include `installer.limits_rev` and `installer.system_rev`, counters that start at 0 at boot and increase whenever the `GET /api/v1/installer/limits` or `.../system` document would change; a change counts as a state change for the stream. No stream message SHALL carry the fields of those documents named in the scenario below.

#### Scenario: Limits stored by another client
- **WHEN** an installer stores a new installer maximum
- **THEN** every stream client receives, within 1000 ms, a state whose `installer.limits_rev` is higher than before, and no stream message contains `max_current_ma`

#### Scenario: Installer data stays off the stream
- **WHEN** every kind of stream message is rendered with the installer resources at their widest
- **THEN** none contains the field `max_current_ma`, `saved`, `apply_pending`, `nominal_voltage_mv`, `extra_host_names`, `wifi_psk_set` or `sntp_server` (the `info` message keeps its own `hostname` and station SSID)

### Requirement: The event stream carries the unit information
The event stream SHALL send each client a message `{"type":"info","info":…}` holding the `GET /api/v1/info` document, right after the first state of every connection, and again when that document changes, at most once per 5000 ms per client.

#### Scenario: Information after connecting
- **WHEN** a client opens the event stream
- **THEN** its first message is a state and its second an `info` message

#### Scenario: Station signal changes
- **WHEN** the station RSSI changes every second for 20 s
- **THEN** each client receives at most one `info` message per 5000 ms, and the last one received holds a value read in the last 15 s
