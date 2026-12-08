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
`GET /api/v1/state` SHALL return the charger's canonical state: status, mode, user, installer, permitted and binding limits, closed gates, requested current, measurements with their age and staleness, clock status, commissioning and PIN status, warnings, the settings revision and the last event sequence number.

#### Scenario: Requested, effective and measured current
- **WHEN** the user limit is 16000 mA, the cable cap 20000 mA and the controller reports 15800 mA
- **THEN** the state shows permanent_ma 16000, permitted_ma 16000 with binding "user", and a measured current_ma of 15800 with its age_ms

#### Scenario: Never-observed measurement
- **WHEN** no voltage reading was ever received
- **THEN** voltage_mv is null

### Requirement: Commands map one-to-one to charger commands
Each command endpoint SHALL submit exactly one charger command (mode, permanent limit, temporary limit, clear temporary limit, pause, resume) and SHALL return 200 with the settings revision when accepted. Handlers SHALL NOT apply limits or gates themselves.

#### Scenario: User lowers the limit during a charge
- **WHEN** a client posts {"limit_ma": 10000} to /api/v1/commands/permanent-limit while charging at 16000 mA
- **THEN** the response is 200 with the new settings_rev and the next control frame sets 10 A

#### Scenario: Mode Off
- **WHEN** a client posts {"mode": "off"} to /api/v1/commands/mode
- **THEN** the response is 200 and the state reports mode "off" and status paused by "mode_off" once the controller confirms

### Requirement: Refusals use explicit codes
A refused command SHALL return 422 for out-of-range values with their bounds, and 409 for state conflicts (clock not set, mode Off, closed gate, controller disabled), with a machine-readable error code and no change applied.

#### Scenario: Limit above the installer maximum
- **WHEN** a client posts {"limit_ma": 40000} with an installer maximum of 32000 mA
- **THEN** the response is 422 with code "limit_out_of_range", min_ma 6000 and max_ma 32000

#### Scenario: Temporary limit without a clock
- **WHEN** a client posts a temporary limit while the clock is unset
- **THEN** the response is 409 with code "clock_not_set"

#### Scenario: Resume with a closed gate
- **WHEN** a client posts to /api/v1/commands/resume while the heartbeat gate is closed
- **THEN** the response is 409 with code "gate_closed" listing "heartbeat_unavailable"

### Requirement: Requests are strict and bounded
The API SHALL refuse with 400 a body that is not valid JSON, has an unknown field or a wrong type; with 413 a body over 1024 bytes; and with 415 a write without Content-Type application/json. No input SHALL cause a panic or unbounded memory use.

#### Scenario: Misspelled field
- **WHEN** a client posts {"limit_a": 10} to /api/v1/commands/permanent-limit
- **THEN** the response is 400 with code "invalid_body" and the limit is unchanged

#### Scenario: Oversized body
- **WHEN** a client posts 2000 bytes to any endpoint
- **THEN** the response is 413 and nothing is applied

#### Scenario: Arbitrary request
- **WHEN** arbitrary method, path, header and body bytes are submitted
- **THEN** the API returns a status code without panic

### Requirement: Core unavailability is reported honestly
If a command cannot be queued to the charger, the API SHALL return 503 "busy" and nothing is applied. If no reply arrives within 1000 ms after queueing, it SHALL return 504 "outcome_unknown".

#### Scenario: Charger loop stalled
- **WHEN** a command is queued and the charger does not reply within 1000 ms
- **THEN** the response is 504 with code "outcome_unknown"

### Requirement: Cross-origin requests are refused
The API SHALL refuse with 403 any request whose Host is not a device address, its hostname or hostname.local, and any request or WebSocket upgrade carrying an Origin other than http:// with an allowed host. It SHALL never send CORS headers.

#### Scenario: CSRF from another site
- **WHEN** a browser page from http://evil.example posts to /api/v1/commands/mode with Origin http://evil.example
- **THEN** the response is 403 with code "origin_rejected" and the mode is unchanged

#### Scenario: DNS rebinding
- **WHEN** a request arrives with Host evil.example resolved to the device address
- **THEN** the response is 403

#### Scenario: Non-browser client
- **WHEN** a request without an Origin header and with Host set to the device IP posts a valid command
- **THEN** it is processed normally

### Requirement: Event stream starts with a snapshot
On every WebSocket connection to /api/v1/events, the first message SHALL be a complete state with its sequence number. Then Nova SHALL send each charger event with its sequence number, and a state when it changed, at most once per 1000 ms and at least every 30 s.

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

### Requirement: Installer configuration resource
With an installer session, GET /api/v1/installer/config SHALL return installer and network settings with secrets reported only as set or not set. PUT SHALL replace them after validation and storage, keep a secret when its field is absent, and report whether a restart is needed.

#### Scenario: Installer lowers the maximum through the API
- **WHEN** an installer session PUTs a maximum of 16000 mA while charging at 32000 mA
- **THEN** the response is 200 with restart_required false, and the permitted current becomes at most 16000 mA

#### Scenario: Invalid installer value
- **WHEN** an installer session PUTs a heartbeat interval of 0 s
- **THEN** the response is 422 with code "invalid_field", field "heartbeat_interval_s", and nothing is stored or applied

#### Scenario: Wi-Fi password kept
- **WHEN** an installer session PUTs a network document without wifi_psk
- **THEN** the stored password is unchanged and the response contains no password

#### Scenario: Storage failure
- **WHEN** the record write fails during a PUT
- **THEN** the response is 503 "storage_error" and the running configuration is unchanged

### Requirement: Restart and factory reset
With an installer session, Nova SHALL restart on POST /api/v1/installer/restart, and SHALL erase all configuration and restart on POST /api/v1/installer/factory-reset only when the body confirms with "factory-reset". Both SHALL answer 202 before acting.

#### Scenario: Unconfirmed factory reset
- **WHEN** an installer session posts {} to /api/v1/installer/factory-reset
- **THEN** the response is 400 and nothing is erased
