# Spec Delta

## MODIFIED Requirements

### Requirement: mDNS announces the hostname
While the station has an address, Nova SHALL answer mDNS queries for `<hostname>.local` with its station address and SHALL announce an HTTP service on port 80. It SHALL send no mDNS packet while the station has no address, and SHALL send no answer to a packet whose header or questions do not parse, or that is itself a response.

#### Scenario: Name lookup
- **WHEN** a host on the LAN resolves `<hostname>.local`
- **THEN** it gets Nova's current station IPv4 address

#### Scenario: Service discovery
- **WHEN** a host on the LAN browses for `_http._tcp.local`
- **THEN** it finds a service named after the hostname, on port 80, with the target `<hostname>.local` and its address

#### Scenario: Simple resolver
- **WHEN** a host asks for `<hostname>.local` from a UDP port other than 5353
- **THEN** the answer goes to that host and port only, and repeats the identifier and the question

#### Scenario: Address changed
- **WHEN** the station gets another address
- **THEN** Nova announces the new address within 5 s, and no later answer carries the old one

#### Scenario: Malformed packet
- **WHEN** a packet whose header or questions do not parse, or whose names point to each other in a loop, reaches UDP port 5353
- **THEN** no answer is sent, nothing panics, and the next well-formed query is answered

#### Scenario: Asker gone
- **WHEN** a device asks from a UDP port other than 5353 and leaves the network before the answer reaches it
- **THEN** Nova answers the next query of another device within 5 s

#### Scenario: Response from another unit
- **WHEN** a packet that is itself an mDNS response reaches Nova
- **THEN** Nova sends nothing
