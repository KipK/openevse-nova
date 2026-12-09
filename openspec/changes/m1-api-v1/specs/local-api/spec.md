# Spec Delta

## Purpose

Defines Nova's local HTTP and WebSocket API v1: the canonical state, the user charging commands, the event stream and the installer resources, with a published OpenAPI contract, explicit error codes and protection against cross-origin abuse.

## ADDED Requirements

### Requirement: Contract published as OpenAPI
The API SHALL be described by an OpenAPI 3.1 document in the repository. Every response body the API produces SHALL validate against the schema of its endpoint and status.

#### Scenario: Response matches the contract
- **WHEN** the host test suite produces the responses of every endpoint, including each error code
- **THEN** each body validates against `api/openapi.yaml`

### Requirement: State resource
`GET /api/v1/state` SHALL return the charger's canonical state: status, mode, user, installer, permitted and binding limits, closed gates, requested current, measurements with their age and staleness, resume delay, clock status, commissioning and PIN status, warnings, the settings revision and the last event sequence number.

#### Scenario: Requested, effective and measured current
- **WHEN** the user limit is 16000 mA, the cable cap 20000 mA and the controller reports 15800 mA
- **THEN** the state shows permanent_ma 16000, permitted_ma 16000 with binding "user", and a measured current_ma of 15800 with its age_ms

#### Scenario: Never-observed measurement
- **WHEN** no voltage reading was ever received
- **THEN** voltage_mv is null

### Requirement: Commands map one-to-one to charger commands
Each command endpoint SHALL submit exactly one charger command (mode, permanent limit, temporary limit, clear temporary limit, pause, resume) and SHALL return 200 with the settings revision when accepted. Handlers SHALL NOT apply limits, gates or timing rules themselves.

#### Scenario: User lowers the limit during a charge
- **WHEN** a client posts {"limit_ma": 10000} to /api/v1/commands/permanent-limit while charging at 16000 mA
- **THEN** the response is 200 with the new settings_rev and the next control frame sets 10 A

#### Scenario: Mode Off
- **WHEN** a client posts {"mode": "off"} to /api/v1/commands/mode
- **THEN** the response is 200 and the state reports mode "off" and status paused by "mode_off" once the controller confirms

### Requirement: Refusals use explicit codes
A refused command SHALL return 422 for out-of-range values with their bounds, and 409 for state conflicts (clock not set, mode Off, closed gate, controller disabled, too soon after a pause), with a machine-readable code and no change applied.

#### Scenario: Limit above the installer maximum
- **WHEN** a client posts {"limit_ma": 40000} with an installer maximum of 32000 mA
- **THEN** the response is 422 with code "limit_out_of_range", min_ma 6000 and max_ma 32000

#### Scenario: Temporary limit without a clock
- **WHEN** a client posts a temporary limit while the clock is unset
- **THEN** the response is 409 with code "clock_not_set"

#### Scenario: Resume with a closed gate
- **WHEN** a client posts to /api/v1/commands/resume while the heartbeat gate is closed
- **THEN** the response is 409 with code "gate_closed" listing "heartbeat_unavailable"

#### Scenario: Resume too soon after a pause
- **WHEN** a client posts pause, then resume 10 s later, with every gate open
- **THEN** the resume gets 409 with code "too_soon" and retry_after_s 50, and no `$FE` is sent

### Requirement: Requests are strict and bounded
The API SHALL refuse with 400 a body that is not valid JSON, has an unknown field or a wrong type; with 413 a body over 1024 bytes; and with 415 a write whose media type is not exactly application/json (an optional charset=utf-8 parameter allowed). No input SHALL cause a panic or unbounded memory use.

#### Scenario: Misspelled field
- **WHEN** a client posts {"limit_a": 10} to /api/v1/commands/permanent-limit
- **THEN** the response is 400 with code "invalid_body" and the limit is unchanged

#### Scenario: Look-alike media type
- **WHEN** a client posts a valid body with Content-Type "text/plain; application/json"
- **THEN** the response is 415 and nothing is applied

#### Scenario: Oversized body
- **WHEN** a client posts 2000 bytes to any endpoint
- **THEN** the response is 413 and nothing is applied

#### Scenario: Arbitrary request
- **WHEN** arbitrary method, path, header and body bytes are submitted
- **THEN** the API returns a status code without panic

### Requirement: Core unavailability is reported honestly
If a command cannot be queued to the charger, the API SHALL return 503 "busy" and apply nothing. If no reply arrives within 1000 ms after queueing, it SHALL return 504 "outcome_unknown", and the contract SHALL tell clients to re-read the state before any retry. A command that got 504 SHALL NOT be applied later: the charger loop drops a queued command whose deadline has passed or whose request was cancelled, and a cancelled request SHALL NOT keep a command slot.

#### Scenario: Charger loop stalled
- **WHEN** a command is queued and the charger does not reply within 1000 ms
- **THEN** the response is 504 with code "outcome_unknown"

#### Scenario: Stalled command is never applied late
- **WHEN** a command got 504 because the charger loop stalled, and the loop then resumes
- **THEN** the loop drops that command and the state does not change because of it

#### Scenario: Cancelled requests do not block commands
- **WHEN** four command requests are cancelled by their clients while the charger loop is stalled, and the loop resumes
- **THEN** their commands are dropped unapplied and a following mode Off command is accepted

### Requirement: Cross-origin requests are refused
The API SHALL refuse with 403 any request whose Host, compared case-insensitively without port, is not an allowed host name or ends with a dot, and any request or WebSocket upgrade with an Origin other than http:// or https:// plus an allowed host name. It SHALL never send CORS headers.

#### Scenario: CSRF from another site
- **WHEN** a browser page from http://evil.example posts to /api/v1/commands/mode with Origin http://evil.example
- **THEN** the response is 403 with code "origin_rejected" and the mode is unchanged

#### Scenario: DNS rebinding
- **WHEN** a request arrives with Host evil.example resolved to the device address
- **THEN** the response is 403

#### Scenario: Host with a trailing dot
- **WHEN** a request arrives with Host "nova-a1b2c3.local."
- **THEN** the response is 403

#### Scenario: Non-browser client
- **WHEN** a request without an Origin header and with Host "NOVA-A1B2C3.local" posts a valid command
- **THEN** it is processed normally

#### Scenario: HTTPS origin from another site
- **WHEN** a request arrives with Host "nova-a1b2c3.local" and Origin "https://evil.example"
- **THEN** the response is 403

#### Scenario: Origin from an allowed name with a foreign scheme
- **WHEN** a request arrives with Host "nova-a1b2c3.local" and Origin "ftp://nova-a1b2c3.local"
- **THEN** the response is 403

### Requirement: Allowed host names
The allowed host names SHALL be exactly: a current IPv4 address of the device, its hostname, hostname.local, hostname.<domain> while the current DHCPv4 lease supplies an acceptable domain, and the installer's extra host names, each matched exactly. The same names SHALL apply on both network interfaces, to Host and Origin, on every route and on the WebSocket upgrade. The 64-byte name bound SHALL apply after the port is stripped. IPv6 literals SHALL be refused.

#### Scenario: Installer extra host name
- **WHEN** the stored extra host names contain "evse.example.org", Nova has restarted, and a request arrives with Host "evse.example.org" and Origin "https://evse.example.org"
- **THEN** it is processed normally

#### Scenario: Rebinding through a configured name is still refused for other names
- **WHEN** the DHCP domain is "lan", the extra host names are ["garage.example.org"], and requests arrive with Host "evil.lan", "nova-a1b2c3.example.org" or "x.garage.example.org"
- **THEN** each gets 403

#### Scenario: Longest name with a port
- **WHEN** a 64-byte extra host name is stored and a request arrives with Host set to that name followed by ":8443"
- **THEN** it is processed normally

#### Scenario: IPv6 literal
- **WHEN** a request arrives with Host "[fe80::1]"
- **THEN** the response is 403

### Requirement: Host names from the DHCP lease
Nova SHALL take the domain only from the DHCPv4 option 15 of the current station lease, SHALL ignore it when option 15 appears more than once or option 52 is present, SHALL strip trailing NUL bytes and lowercase it, and SHALL accept it only if it is a valid DNS name, keeps hostname.<domain> within 64 bytes, is not under localhost, local or a loopback alias, and, when it has a single label, is one of lan, home, internal, localdomain or corp.

#### Scenario: Name from the router's DHCP domain
- **WHEN** the current lease carries the domain "Lan" and a browser posts a valid command with Host "nova-a1b2c3.lan" and Origin "http://nova-a1b2c3.lan"
- **THEN** it is processed normally

#### Scenario: Event stream through the router's name
- **WHEN** the current lease carries the domain "fritz.box" and a WebSocket upgrade arrives with Origin "http://nova-a1b2c3.fritz.box:80"
- **THEN** the upgrade is accepted

#### Scenario: Public top-level domain from DHCP
- **WHEN** the current lease carries the domain "com"
- **THEN** a request with Host "nova-a1b2c3.com" gets 403

#### Scenario: Invalid DHCP domain
- **WHEN** the current lease carries a domain with a non-ASCII byte, an empty label, or a length that makes hostname.<domain> longer than 64 bytes
- **THEN** it is ignored as if absent and GET /api/v1/installer/system reports dhcp_domain null

#### Scenario: NUL-terminated DHCP domain
- **WHEN** the current lease carries the domain bytes "lan" followed by a NUL byte
- **THEN** Host "nova-a1b2c3.lan" is processed

#### Scenario: DHCP domain with a trailing dot
- **WHEN** the current lease carries the domain "lan."
- **THEN** it is ignored and Host "nova-a1b2c3.lan" gets 403

#### Scenario: Loopback or mDNS DHCP domain
- **WHEN** the current lease carries the domain "localhost", "x.local" or "x.localhost6"
- **THEN** it is ignored and dhcp_domain is null

#### Scenario: Reserved home domain
- **WHEN** the current lease carries the domain "home.arpa"
- **THEN** Host "nova-a1b2c3.home.arpa" is processed

#### Scenario: Split or overloaded domain option
- **WHEN** an ACK carries option 15 twice, or carries option 52
- **THEN** the domain is ignored and dhcp_domain is null

### Requirement: DHCP domain follows the station lease
Each DHCP acknowledgement on the station interface SHALL replace the DHCP domain, and the domain SHALL be cleared when the lease ends, the station disconnects or an acknowledgement carries no valid domain. In access-point-only mode there SHALL be no DHCP domain.

#### Scenario: DHCP domain changes
- **WHEN** the lease carried the domain "lan" and is renewed with the domain "home"
- **THEN** a request with Host "nova-a1b2c3.lan" gets 403 and one with Host "nova-a1b2c3.home" is processed

#### Scenario: DHCP lease lost
- **WHEN** the lease that carried the domain "lan" expires or the station disconnects
- **THEN** a request with Host "nova-a1b2c3.lan" gets 403, and Host "nova-a1b2c3.local" is still processed

#### Scenario: Renewal without a domain
- **WHEN** the lease carried the domain "lan" and a renewal ACK carries no option 15
- **THEN** dhcp_domain becomes null and Host "nova-a1b2c3.lan" gets 403

#### Scenario: Provisioning access point only
- **WHEN** Nova runs only its provisioning access point, with no station lease
- **THEN** dhcp_domain is null, and Host "nova-a1b2c3.local" and the access-point address are processed

### Requirement: Event stream starts with a snapshot
On every WebSocket connection to /api/v1/events, the first message SHALL be a complete state with its sequence number. Then Nova SHALL send each charger event with its sequence number, and a state when it changed, at most once per 1000 ms and at least every 30 s. States are display snapshots and may lag an event already sent.

#### Scenario: Client connects
- **WHEN** a client opens the event stream
- **THEN** the first message is {"type": "state"} with a seq equal to the last event sequence number

#### Scenario: Reconnect
- **WHEN** a client reconnects after a Nova restart
- **THEN** it receives a new complete state first

### Requirement: Missed events trigger a resync
A sequence gap SHALL be visible to clients. When a client's outbound queue of 8 messages overflows or it lags the event fan-out, Nova SHALL drop its queued messages and send a state marked resync before any further event.

#### Scenario: Slow client
- **WHEN** a client does not read and 20 events occur
- **THEN** its next message is a state with "resync": true, and other clients receive every event

#### Scenario: Charger queue overflow
- **WHEN** the charger drops events before the API drains them
- **THEN** clients see a seq gap and receive a state within 1000 ms

### Requirement: Bounded clients
Nova SHALL serve at most 3 WebSocket clients and SHALL refuse a further upgrade with 503 "too_many_clients". Client text frames SHALL be ignored, and a client frame over 125 bytes SHALL close that connection.

#### Scenario: Fourth client
- **WHEN** 3 clients are connected and a fourth requests an upgrade
- **THEN** it receives 503 and the three others are unaffected

### Requirement: Additive versioning within v1
All routes SHALL be under /api/v1. Within v1, changes SHALL only add optional response fields, endpoints or enum values; a breaking change SHALL use a new path prefix. The info resource SHALL report the API version.

#### Scenario: Version reported
- **WHEN** a client reads /api/v1/info
- **THEN** api_version starts with "1."

### Requirement: Installer limits resource applies in place
With an installer session, PUT /api/v1/installer/limits SHALL validate and store the installer maximum, then apply it without a restart. Installer writes SHALL be serialised, and the charger SHALL only ever receive the latest accepted value (stored, or an unsaved decrease), so an older value never lands after a newer one. If not confirmed within 1000 ms, the response SHALL be 504 "stored_apply_pending".

#### Scenario: Installer lowers the maximum through the API
- **WHEN** an installer session PUTs {"max_current_ma": 16000} while charging at 32000 mA
- **THEN** the response is 200 and `$SC 16 V` is the next control frame, without a restart

#### Scenario: Two PUTs with a stalled core
- **WHEN** a PUT of 32000 mA gets 504 because the charger loop stalls, then a PUT of 16000 mA is stored before the loop resumes
- **THEN** once the loop resumes the charger applies 16000 mA and never 32000 mA, and the stored value is 16000 mA

#### Scenario: Commissioning sets the running limit
- **WHEN** an installer session PUTs {"max_current_ma": 32000} on a fresh unit
- **THEN** the running permanent limit is 32000 mA, not 6000 mA, and the stored user record holds 32000 mA

#### Scenario: Invalid installer value
- **WHEN** an installer session PUTs {"max_current_ma": 100000}
- **THEN** the response is 422 with code "invalid_field", field "max_current_ma", and nothing is stored or applied

#### Scenario: Storage failure on an increase
- **WHEN** the record write fails during a PUT that raises the maximum
- **THEN** the response is 503 "storage_error" and the running maximum is unchanged

#### Scenario: Storage failure on a decrease
- **WHEN** the record write fails during a PUT that lowers the maximum
- **THEN** the lower maximum is applied, the response is 200 with "saved": false, and the warning "installer configuration not saved" is shown

#### Scenario: Failed write above an unsaved decrease
- **WHEN** 32000 mA is stored, 16000 mA is running unsaved, and a PUT of 24000 mA fails to write
- **THEN** the response is 503 "storage_error" and the charger stays at 16000 mA

#### Scenario: Unsaved decrease while an older value is in flight
- **WHEN** a PUT of 32000 mA is waiting for the stalled charger loop and a PUT of 16000 mA fails to write
- **THEN** once the loop resumes the charger ends at 16000 mA and never stays at 32000 mA

### Requirement: Installer system resource applies at restart
With an installer session, GET /api/v1/installer/system SHALL return voltage, hostname, extra host names, Wi-Fi and SNTP settings with secrets reported only as set or not, plus the DHCP domain currently accepted for host names, or null. PUT SHALL validate and store them in one write, keep a secret whose field is absent, and report that a restart is required.

#### Scenario: Wi-Fi password kept
- **WHEN** an installer session PUTs a system document without wifi_psk
- **THEN** the stored password is unchanged, the response has restart_required true and contains no password

#### Scenario: Extra host names stored
- **WHEN** an installer session PUTs a system document with extra_host_names ["nova.lan", "evse.example.org"]
- **THEN** the response has restart_required true and a following GET returns the same two names

### Requirement: Extra host names are validated
PUT /api/v1/installer/system SHALL refuse with 400 more than 4 extra host names or one over 64 bytes, and with 422 "invalid_field" and field "extra_host_names" a well-typed name outside the configuration rule, storing nothing.

#### Scenario: Loopback extra host name
- **WHEN** an installer session PUTs a system document with extra_host_names ["localhost"]
- **THEN** the response is 422 with code "invalid_field" and field "extra_host_names", and nothing is stored

#### Scenario: Too many extra host names
- **WHEN** an installer session PUTs a system document with 5 extra host names
- **THEN** the response is 400 with code "invalid_body" and nothing is stored

### Requirement: Restart and factory reset
With an installer session, Nova SHALL restart on POST /api/v1/installer/restart. A factory reset SHALL need the confirmation "factory-reset" and the current PIN, SHALL pause charging and wait up to 10000 ms for the controller to stop or the link to be down before erasing, and SHALL answer 202 before erasing.

#### Scenario: Unconfirmed factory reset
- **WHEN** an installer session posts {"current_pin": "482916"} to /api/v1/installer/factory-reset
- **THEN** the response is 400 and nothing is erased

#### Scenario: Factory reset during a charge
- **WHEN** a confirmed factory reset with the correct PIN arrives while charging
- **THEN** `$FS` is sent, the erase starts only after the controller reports it stopped charging, and the response is 202

#### Scenario: Pause not confirmed
- **WHEN** the controller still reports charging 10000 ms after the reset's pause
- **THEN** the response is 503 "pause_not_confirmed" and nothing is erased
