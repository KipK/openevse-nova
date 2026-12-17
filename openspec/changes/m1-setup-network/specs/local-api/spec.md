# Spec Delta

## MODIFIED Requirements

### Requirement: Installer system resource applies at restart
With an installer session, GET /api/v1/installer/system SHALL return voltage, hostname, extra host names, the stored Wi-Fi SSID with its password reported only as set or not, and SNTP settings. PUT SHALL validate and store voltage, hostname, extra host names and SNTP settings in one write, keep the extra host names when their field is absent, keep the stored Wi-Fi network, and report that a restart is required. A PUT document SHALL carry no Wi-Fi field: one that carries `wifi_ssid` or `wifi_psk` SHALL be refused with 400 "invalid_body", like any unknown field, and nothing SHALL be stored. The station network SHALL be set only through the Wi-Fi join.

#### Scenario: Wi-Fi fields refused
- **WHEN** an installer session PUTs a system document that carries `wifi_ssid` or `wifi_psk`
- **THEN** the response is 400 with code "invalid_body", the response contains no password, and nothing is stored

#### Scenario: Wi-Fi network kept
- **WHEN** an installer session PUTs a system document with another hostname
- **THEN** the stored Wi-Fi SSID and password are unchanged, the response has restart_required true and contains no password

#### Scenario: Extra host names stored
- **WHEN** an installer session PUTs a system document with extra_host_names ["nova.lan", "evse.example.org"]
- **THEN** the response has restart_required true and a following GET returns the same two names

#### Scenario: PUT and join in either order
- **WHEN** a system PUT of another hostname and a successful Wi-Fi join are stored one after the other, in either order
- **THEN** the stored record holds the PUT's hostname and the join's SSID and password

## ADDED Requirements

### Requirement: Wi-Fi join route
`POST /api/v1/installer/wifi-join` SHALL need an installer session, through the provisioning access point and through the station alike. It SHALL take `wifi_ssid` and an optional `wifi_psk`. It SHALL answer 202 with a new join number once the radio owner has taken the request, and 503 `busy` while a scan, a join, a station attempt or the cool-down after a failed scan runs, or when the radio owner has not taken the request within 2 s. The answer SHALL never contain a password.

#### Scenario: Join accepted
- **WHEN** an installer session on the access point posts `{"wifi_ssid": "home", "wifi_psk": "correct horse"}`
- **THEN** the answer is 202 with a join number, and the answer contains no password

#### Scenario: Join accepted through the station
- **WHEN** an installer session on the owner's network posts a valid join request to Nova's station address
- **THEN** the answer is 202 with a join number, and it reaches the client before the station leaves its network

#### Scenario: Join while a scan runs
- **WHEN** a join request arrives while a Wi-Fi scan runs
- **THEN** the answer is 503 `busy` at once and no join starts

#### Scenario: No session
- **WHEN** a join request carries no installer session
- **THEN** the answer is 401 and no join starts

### Requirement: The Wi-Fi join body follows the configuration rules
The join route SHALL refuse with 422 "invalid_field", naming the field, an empty or invalid `wifi_ssid`, or a `wifi_psk` that is neither empty nor 8 to 63 printable ASCII characters, and SHALL start no join. An absent `wifi_psk` SHALL keep the stored password and SHALL be accepted only when `wifi_ssid` equals the stored SSID; for any other SSID it SHALL be refused with 422 "invalid_field" and field `wifi_psk`. An empty `wifi_psk` SHALL mean an open network.

#### Scenario: Invalid SSID
- **WHEN** a join request carries an empty `wifi_ssid`
- **THEN** the answer is 422 with code "invalid_field" and field "wifi_ssid", and no join starts

#### Scenario: Short password
- **WHEN** a join request carries a `wifi_psk` of 7 characters
- **THEN** the answer is 422 with code "invalid_field" and field "wifi_psk", the answer contains no password, and no join starts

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
