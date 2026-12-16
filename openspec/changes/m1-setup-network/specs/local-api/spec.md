# Spec Delta

## ADDED Requirements

### Requirement: Setup join route
`POST /api/v1/installer/wifi-join` SHALL need an installer session. It SHALL take `wifi_ssid` and an optional `wifi_psk`, with the rules and meaning of the system resource. It SHALL exist only through the provisioning access point; through the station it answers 404. It SHALL answer 202 with a new join number once the radio owner has taken the request, and 503 `busy` at once while a scan, a join or a station attempt runs.

#### Scenario: Join accepted
- **WHEN** an installer session on the access point posts `{"wifi_ssid": "home", "wifi_psk": "correct horse"}`
- **THEN** the answer is 202 with a join number, and the answer contains no password

#### Scenario: Join through the station
- **WHEN** an installer session on the owner's network posts a valid join request to Nova's station address
- **THEN** the answer is 404 `not_found` and the station stays on its network

#### Scenario: Join while a scan runs
- **WHEN** a join request arrives while a Wi-Fi scan runs
- **THEN** the answer is 503 `busy` at once and no join starts

#### Scenario: Invalid SSID
- **WHEN** a join request carries an empty `wifi_ssid`
- **THEN** it is refused like the same value in `PUT /api/v1/installer/system`, and no join starts

#### Scenario: No session
- **WHEN** a join request carries no installer session
- **THEN** the answer is 401 and no join starts

### Requirement: The info document reports the setup join
`info.network.join` SHALL be null until a setup join is requested in the current boot. It SHALL then carry the number of the latest join, its state (`joining`, `joined` or `failed`), and for a failure one reason among `not_found`, `wrong_password`, `no_address`, `not_saved` and `failed`. A join's outcome SHALL never be reported under another join's number.

#### Scenario: Outcome of a wrong password
- **WHEN** join 1 fails on a refused password
- **THEN** the info document shows join 1, state `failed`, reason `wrong_password`

#### Scenario: A later join
- **WHEN** join 1 failed and join 2 is accepted
- **THEN** every later info document shows join 2, state `joining`, until join 2 ends, and never join 2 with join 1's outcome

#### Scenario: Join succeeded
- **WHEN** a join succeeds
- **THEN** the info document shows that join, state `joined`, and `network.station` holds the new SSID and its IPv4 address

### Requirement: Portal release route
`POST /api/v1/setup/portal-done` SHALL need no session and SHALL exist only through the provisioning access point; through the station it answers 404. It SHALL mark the requesting access-point client as having released the portal, answer 204, and change nothing else.

#### Scenario: Phone releases the portal
- **WHEN** a phone on the access point posts `{}` to `/api/v1/setup/portal-done` under Host `192.168.4.1`
- **THEN** the answer is 204 and that phone's next connectivity probe gets the success answer

#### Scenario: Release through the station
- **WHEN** a host on the owner's network posts to `/api/v1/setup/portal-done`
- **THEN** the answer is 404 `not_found`

#### Scenario: Release from a foreign origin
- **WHEN** a page with Origin `http://evil.example` posts to `/api/v1/setup/portal-done` through the access point
- **THEN** the answer is 403 `origin_rejected` and no client is marked
