## MODIFIED Requirements

### Requirement: Provisioning access point starts when the station cannot
Nova SHALL start a provisioning access point immediately when no SSID is stored, and after 60 s without a station connection otherwise, keeping the station retries running. The access point SHALL stop when the station connects, unless the temporary window from a physical request is active. After a successful Wi-Fi join made while the access point was up, it SHALL stay up until the next restart even if that window ends.

#### Scenario: Owner's network gone
- **WHEN** a configured unit outside the temporary window has had no station connection for 60 s
- **THEN** the provisioning access point comes up with the access-point password in force, and stops once the station connects again

#### Scenario: Access point kept after a setup join
- **WHEN** a Wi-Fi join succeeds while a phone is associated to the access point
- **THEN** the access point stays up beside the connected station, and the phone can still reach 192.168.4.1

#### Scenario: Physical access with the station connected
- **WHEN** a physical access-point request is accepted while the station has an address
- **THEN** the access point stays available beside the station for the temporary window

## ADDED Requirements

### Requirement: Temporary access from the board
On a working radio a physical request SHALL enable the normal WPA2 service within 10 s until restart or 300 s from last acceptance. Credentials, permissions, charge rules, station settings and retries SHALL remain unchanged. Reject busy requests during scans, joins, OTA, reset, restore or pending restart without queuing. Expiry SHALL wait for a scan or join to finish, then follow normal fallback and setup restart rules.

#### Scenario: Custom AP password
- **WHEN** a gesture succeeds with a custom access-point password in force
- **THEN** the default password fails, protected routes still require authentication and the station retries if interrupted

#### Scenario: Expiry with a healthy station
- **WHEN** another gesture succeeds 250 s later and the station remains connected without a setup join
- **THEN** the access point closes 300 s after that second request without restarting Nova

#### Scenario: Network still absent
- **WHEN** the station has been disconnected for 90 s at expiry
- **THEN** the fallback access point stays up until the station reconnects

#### Scenario: Successful setup join
- **WHEN** a join succeeds 280 s into the window
- **THEN** the access point stays up until the ordinary setup restart due 300 s after the join

#### Scenario: Scan underway
- **WHEN** a gesture requests the access point while a Wi-Fi scan is running
- **THEN** the scan completes normally and no delayed radio change follows from the press
