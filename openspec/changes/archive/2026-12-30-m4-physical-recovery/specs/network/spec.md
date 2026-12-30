## MODIFIED Requirements

### Requirement: Provisioning access point starts when the station cannot
Nova SHALL start a provisioning access point immediately when no SSID is stored, and after 60 s without a station connection otherwise, keeping the station retries running. The access point SHALL stop when the station connects, except during the temporary access from the board, and after a successful Wi-Fi join made while it was up, when it SHALL stay up until the next restart.

#### Scenario: Owner's network gone
- **WHEN** a configured unit has had no station connection for 60 s
- **THEN** the provisioning access point comes up with the access-point password in force, and stops once the station connects again

#### Scenario: Access point kept after a setup join
- **WHEN** a Wi-Fi join succeeds while a phone is associated to the access point
- **THEN** the access point stays up beside the connected station, and the phone can still reach 192.168.4.1

## ADDED Requirements

### Requirement: Temporary access from the board
A physical request SHALL bring up the access point, with the password in force, within 10 s of the request or of the end of the connection attempt, scan or join under way. A request that waited more than 30 s SHALL be dropped, and one during a firmware update, a factory reset or a pending restart SHALL be ignored. Credentials, permissions, charge rules and station settings SHALL NOT change. If the radio refuses the access point, the station SHALL be restored and the request dropped.

#### Scenario: Physical access with the station connected
- **WHEN** a physical request is accepted while the station is connected
- **THEN** the access point is up beside the station for 300 s, also after the station reconnects

#### Scenario: Custom AP password
- **WHEN** a request is applied with a custom access-point password in force
- **THEN** the default password fails and protected routes still require authentication

#### Scenario: Scan under way
- **WHEN** a request arrives during a Wi-Fi scan
- **THEN** the scan answers normally, then the access point comes up

#### Scenario: Upload under way
- **WHEN** a request arrives during a firmware upload
- **THEN** the radio does not change, also after the upload, and the upload continues

#### Scenario: No stored network
- **WHEN** a request arrives on a unit without a stored network
- **THEN** the access point stays up as before

### Requirement: Temporary access ends by itself
The temporary access SHALL end 300 s after its latest request was applied. The access point SHALL then stop if the station is connected, else once it connects. An end that falls during a firmware update or a factory reset SHALL wait for it. Opening and closing MAY interrupt the station, which SHALL reconnect by itself.

#### Scenario: Expiry with a healthy station
- **WHEN** another request is applied 250 s after the first and the station stays connected without a setup join
- **THEN** the access point closes 300 s after the second request without restarting Nova, and the station reconnects if interrupted

#### Scenario: Network still absent
- **WHEN** the station is not connected at the end of the 300 s
- **THEN** the access point stays up until the station connects

#### Scenario: Successful setup join
- **WHEN** a join succeeds 280 s into the temporary access
- **THEN** the access point stays up until the ordinary setup restart due 300 s after the join
