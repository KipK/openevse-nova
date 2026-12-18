# Spec Delta

## MODIFIED Requirements

### Requirement: Installer system resource applies at restart
With an installer session, GET /api/v1/installer/system SHALL return voltage, hostname, extra host names, the stored Wi-Fi SSID with its password reported only as set or not, and SNTP settings. PUT SHALL validate and store voltage, hostname, extra host names and SNTP settings in one write, keep the extra host names when their field is absent, keep the stored Wi-Fi network, and report that a restart is required. A PUT document SHALL carry no Wi-Fi field: one that carries `wifi_ssid` or `wifi_psk` SHALL be refused with 400 "invalid_body", like any unknown field, and nothing SHALL be stored. The station network SHALL be set only through the Wi-Fi join.

#### Scenario: Wi-Fi fields refused
- **WHEN** an installer session PUTs a system document that carries `wifi_ssid` or `wifi_psk`
- **THEN** the response is 400 with code "invalid_body", the response contains no password, and nothing is stored

#### Scenario: Wi-Fi password kept
- **WHEN** an installer session PUTs a system document with another hostname
- **THEN** the stored Wi-Fi SSID and password are unchanged, the response has restart_required true and contains no password

#### Scenario: Extra host names stored
- **WHEN** an installer session PUTs a system document with extra_host_names ["nova.lan", "evse.example.org"]
- **THEN** the response has restart_required true and a following GET returns the same two names

#### Scenario: PUT and join in either order
- **WHEN** a system PUT of another hostname and a successful Wi-Fi join are stored one after the other, in either order
- **THEN** the stored record holds the PUT's hostname and the join's SSID and password

### Requirement: Allowed host names
The allowed host names SHALL be exactly: the current IPv4 address of the network interface the request came through, the device's hostname, hostname.local, and the installer's extra host names, each matched exactly. No name SHALL be taken from the DHCP lease. The same names SHALL apply on both network interfaces, to Host and Origin, on every route and on the WebSocket upgrade; the station's address SHALL not be allowed through the provisioning access point, nor the access point's address through the station. The 64-byte name bound SHALL apply after the port is stripped. IPv6 literals SHALL be refused.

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

#### Scenario: Access point address through the station
- **WHEN** the provisioning access point is up beside a connected station and a request arrives through the station with Host "192.168.4.1"
- **THEN** the response is 403 `origin_rejected`

## ADDED Requirements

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
