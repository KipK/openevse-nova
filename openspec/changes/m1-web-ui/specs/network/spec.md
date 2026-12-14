# Spec Delta

## ADDED Requirements

### Requirement: A Wi-Fi scan leaves the radio policy unchanged
A Wi-Fi scan SHALL run only on an installer request, one at a time, in the task that owns the radio. It SHALL store nothing, start no station connection and change no retry timer. After it, the radio SHALL be in the mode the Wi-Fi policy asks for.

#### Scenario: Scan on an access-point-only unit
- **WHEN** a scan runs on a unit with no stored SSID
- **THEN** the access point is up afterwards in the same mode as before, and no connection attempt starts

#### Scenario: Scan with a stored network
- **WHEN** a scan runs while the station waits for its next retry
- **THEN** the next retry happens at the time it was due before the scan

### Requirement: A scan keeps the setup client associated
A scan SHALL NOT disassociate a client of the provisioning access point. The client's HTTP and WebSocket sessions SHALL survive the scan, which may delay its traffic by at most the scan's duration.

#### Scenario: Phone on the access point scans
- **WHEN** a phone associated to the access point requests a scan
- **THEN** it stays associated and receives the scan answer on the same connection
