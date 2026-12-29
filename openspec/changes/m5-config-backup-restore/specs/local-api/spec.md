# local-api Delta Specification

## MODIFIED Requirements

### Requirement: Requests are strict and bounded
The API SHALL refuse with 400 a body that is not valid JSON, has an unknown field or a wrong type; with 413 a JSON body over 1024 bytes (8192 bytes for PUT /api/v1/installer/backup alone); and with 415 a write whose media type is not exactly application/json (an optional charset=utf-8 parameter allowed). No input SHALL cause a panic or unbounded memory use.

#### Scenario: Misspelled field
- **WHEN** a client posts {"limit_a": 10} to /api/v1/commands/permanent-limit
- **THEN** the response is 400 with code "invalid_body" and the limit is unchanged

#### Scenario: Look-alike media type
- **WHEN** a client posts a valid body with Content-Type "text/plain; application/json"
- **THEN** the response is 415 and nothing is applied

#### Scenario: Oversized body
- **WHEN** a client posts 2000 bytes to a command endpoint
- **THEN** the response is 413 and nothing is applied

#### Scenario: Arbitrary request
- **WHEN** arbitrary method, path, header and body bytes are submitted
- **THEN** the API returns a status code without panic

#### Scenario: List that starts with a comma
- **WHEN** an installer puts a body with `"extra_host_names": [,"a"]`
- **THEN** the response is 400 with code "invalid_body" and nothing is stored

#### Scenario: Mode written as an object
- **WHEN** a client posts {"mode": {"off": null}} to /api/v1/commands/mode
- **THEN** the response is 400 with code "invalid_body" and the mode is unchanged

#### Scenario: Route-specific bound
- **WHEN** an installer sends a valid 2048-byte backup, a 1025-byte schedule or an 8193-byte backup
- **THEN** the first passes the size check and the others return 413 without changing anything

## ADDED Requirements

### Requirement: Portable settings document
GET /api/v1/installer/backup SHALL return 200 with one saved JSON snapshot fitting the PUT limit and `Cache-Control: no-store`. Pending writes SHALL give 503 `busy` if consistency cannot be guaranteed. A target without a readable commissioned configuration SHALL give 409 `restore_not_ready`, or 409 `restore_incomplete` after an interrupted restore.

#### Scenario: Concurrent store
- **WHEN** a settings write overlaps a download
- **THEN** the result is a consistent saved snapshot or 503 `busy`, never a mix or a pending edit represented as saved

### Requirement: Version 1 shape
Version 1 SHALL contain exactly `version` (integer 1), `circuit` (max_current_ma, phases, nominal_voltage_mv), `permanent_ma`, `schedule`, `shedding`, `solar`, `measurements`, `vehicle`, `led`, `display_text` and `wake`. Each section SHALL use its API v1 PUT shape and units, including explicit defaults, empty sources, HTTP selections, topics, retained policy and range unit.

#### Scenario: Saved settings round trip
- **WHEN** a charger with six slots, HTTP vehicle data, MQTT power, escaped topic names and a 16000 mA permanent limit is exported
- **THEN** the file passes PUT validation on the same eligible charger and reproduces all listed settings

### Requirement: Local-only settings
No response, event or log SHALL expose a secret or verifier through backup. The document SHALL omit network and broker connection settings, access controls, badges, controller settings, live values, counters, history, active mode and temporary or session state. Only the authenticated download SHALL carry the file.

#### Scenario: Authenticated export
- **WHEN** the installer downloads settings after provisioning all credentials and configuring badges
- **THEN** the file contains no PIN, Wi-Fi or MQTT password, input token, hash, badge identifier or access rule

### Requirement: Complete file validation
PUT /api/v1/installer/backup SHALL validate every member before writing. Duplicate or missing keys SHALL give 400 `invalid_body`, unknown versions 422 `backup_version` and invalid settings 422 `backup_invalid` with a field path. Checks SHALL include ranges, source exclusivity, topic conflicts against local broker settings, combined record sizes and equal refresh delays. Errors SHALL echo no supplied value.

#### Scenario: Invalid last field
- **WHEN** a valid file except for an out-of-range final LED setting is submitted
- **THEN** the response is 422 naming that field and no setting changes

#### Scenario: Invalid combination
- **WHEN** a source names both HTTP and a topic, a topic falls under the local base topic, the combined MQTT record exceeds its budget or refresh delays disagree
- **THEN** each file gets 422 before any record changes

#### Scenario: Older reader or hostile file
- **WHEN** version 2, a duplicate nested field, a broker address or an omitted schedule is submitted
- **THEN** the version gets 422 and each malformed version 1 file gets 400, with no writes

### Requirement: Restore admission
Restore SHALL require matching commissioned circuit values (including those preserved for retry), a confirmed image, durable and active Off, no open charge session, Boost, temporary or session limit, and fresh evidence of no vehicle with the relay open. Conflicting operations SHALL give 503 `busy`, circuit mismatch 409 `circuit_mismatch` and other failed preconditions 409 `restore_not_ready` with a reason.

#### Scenario: Evidence after upload
- **WHEN** the controller reading at admission predates full reception, is older than 1000 ms, comes from an earlier sync, reports a fault or does not show state A or asleep with vehicle and relay flags clear
- **THEN** Nova cannot use it to start writing and refuses with 409 `restore_not_ready` unless a qualifying reading is obtained

#### Scenario: Wrong circuit
- **WHEN** a file from a 32000 mA circuit is uploaded to a 16000 mA circuit
- **THEN** the response is 409 `circuit_mismatch` and the target retains every setting

#### Scenario: Target not ready
- **WHEN** the image is unconfirmed, Off is unsaved, a session limit remains, a vehicle is connected or the controller reading is stale
- **THEN** each request is refused with 409 and no record changes

### Requirement: Restore outcome
Success SHALL return 200 `{"restart":true}` only after durable completion and initiate a restart even on response loss. Storage failure SHALL give 503 `restore_failed` when a reply is possible.

#### Scenario: Storage fails during a restore
- **WHEN** the first source record is saved but the second write fails
- **THEN** the PUT answers 503 and the next GET answers 409 `restore_incomplete`
