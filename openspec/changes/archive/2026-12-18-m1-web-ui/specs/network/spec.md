# Spec Delta

## ADDED Requirements

### Requirement: The station interface runs whenever the access point is up
While the provisioning access point is up, the radio SHALL run the station interface too: retrying the stored network, or idle when no SSID is stored. An idle station SHALL never attempt a connection.

#### Scenario: Fresh unit
- **WHEN** a unit with no stored SSID starts
- **THEN** the radio runs the access point and an idle station, and no station connection attempt is made

### Requirement: A Wi-Fi scan leaves the radio policy unchanged
A Wi-Fi scan SHALL run only on an installer request, one at a time, in the task that owns the radio. It SHALL store nothing, start no station connection, change no retry timer and never change the radio mode. A retry that falls due during a scan, or during the cool-down after a timed-out scan, SHALL start when it ends.

#### Scenario: Scan on a unit with no stored SSID
- **WHEN** a scan runs on a unit with no stored SSID
- **THEN** the radio mode is the same before, during and after it, and no connection attempt starts

#### Scenario: Scan with a stored network
- **WHEN** a scan runs while the station waits for its next retry, due after the scan ends
- **THEN** the next retry happens at the time it was due before the scan

### Requirement: A scan keeps the setup client associated
A scan SHALL NOT disassociate a client of the provisioning access point. The client's HTTP and WebSocket sessions SHALL survive the scan, which may delay its traffic by at most the scan's duration.

#### Scenario: Phone on the access point scans
- **WHEN** a phone associated to the access point requests a scan
- **THEN** it stays associated and receives the scan answer on the same connection

### Requirement: Nova answers ping
Nova SHALL answer ICMP echo requests on the station and access-point interfaces, as a diagnostic that needs no credential and reveals nothing beyond reachability.

#### Scenario: Ping through the access point
- **WHEN** a phone associated to the access point pings 192.168.4.1
- **THEN** it receives echo replies

