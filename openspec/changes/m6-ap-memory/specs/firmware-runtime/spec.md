## ADDED Requirements

### Requirement: The access point's services hold memory only while it runs
The HTTP connections, the DHCP server and the name server of the provisioning access point SHALL take their working memory when the access point starts and give it back when it has stopped and their current request has ended. While the access point is off they SHALL hold at most 1,024 B together, besides the socket table of its network stack.

#### Scenario: Station connected
- **WHEN** the access point stops because the station has connected, and no client uses it
- **THEN** its services hold no heap within 5 s, and the free heap is at least 14,000 B above the same image with the access point on

#### Scenario: Repeated starts and stops
- **WHEN** the access point has started and stopped 10 times
- **THEN** the free heap with the access point off is within 512 B of its value after the first stop

#### Scenario: Request in progress
- **WHEN** the access point stops while a request received through it is being served
- **THEN** the request is not cut by the release of the memory, and the memory is freed once the connection has ended, within 60 s

### Requirement: HTTP clients leave room for the access point
While the services of the access point hold no memory, an allocation made for an HTTP client SHALL be refused when it would leave less than the HTTP heap floor plus the memory of these services. Once they hold it, the HTTP heap floor alone SHALL apply.

#### Scenario: Many clients while the access point is off
- **WHEN** clients of the station open connections and event streams until they are refused, and the access point then starts
- **THEN** its services get their memory at the first try

### Requirement: A running access point is always served
Within 5 s of its start, when the memory is there, the provisioning access point SHALL answer DHCP, name and HTTP requests, with as many HTTP connections as before this requirement (3), whatever made it start. When the memory for one of these services is short, Nova SHALL NOT reset, SHALL start the services it can, and SHALL try the missing ones again at least every second while the access point runs.

#### Scenario: Network lost
- **WHEN** the station has been without its network for 60 s and the access point starts
- **THEN** a phone that joins it gets an address and opens the page at 192.168.4.1

#### Scenario: Beside a connected station
- **WHEN** the access point starts from the board button while MQTT is connected and two pages are open
- **THEN** a phone that joins it gets an address and opens the page at 192.168.4.1

#### Scenario: Memory short at the start
- **WHEN** the access point starts while less memory is free than its services need, and memory is freed 10 s later
- **THEN** the unit does not reset, and all its services answer within 2 s of that release

#### Scenario: Stopped then started at once
- **WHEN** the access point stops and starts again while one of its connections is still open
- **THEN** its three HTTP connections accept clients again once that connection has ended
