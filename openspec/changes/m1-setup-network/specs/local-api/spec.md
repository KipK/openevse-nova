# Spec Delta

## ADDED Requirements

### Requirement: Wi-Fi join route
`POST /api/v1/installer/wifi-join` SHALL need an installer session, through the provisioning access point and through the station alike. It SHALL take `wifi_ssid` and an optional `wifi_psk`, with the rules and meaning of the system resource. It SHALL answer 202 with a new join number once the radio owner has taken the request, and 503 `busy` at once while a scan, a join or a station attempt runs. The answer SHALL never contain a password.

#### Scenario: Join accepted
- **WHEN** an installer session on the access point posts `{"wifi_ssid": "home", "wifi_psk": "correct horse"}`
- **THEN** the answer is 202 with a join number, and the answer contains no password

#### Scenario: Join accepted through the station
- **WHEN** an installer session on the owner's network posts a valid join request to Nova's station address
- **THEN** the answer is 202 with a join number, and it reaches the client before the station leaves its network

#### Scenario: Join while a scan runs
- **WHEN** a join request arrives while a Wi-Fi scan runs
- **THEN** the answer is 503 `busy` at once and no join starts

#### Scenario: Invalid SSID
- **WHEN** a join request carries an empty `wifi_ssid`
- **THEN** it is refused like the same value in `PUT /api/v1/installer/system`, and no join starts

#### Scenario: No session
- **WHEN** a join request carries no installer session
- **THEN** the answer is 401 and no join starts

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
