# api-auth Delta Specification

## MODIFIED Requirements

### Requirement: Each route belongs to pages in one table
Except for the two input POSTs, every route that is not open to all SHALL name the pages that give access to it, and a write that stores a setting SHALL name one at most. The two input POSTs SHALL be classified separately as token-only in the same table. A read MAY name several when the pages show it. A resource SHALL NOT hold settings of a page that can be open together with settings of a page that cannot.

#### Scenario: Measurements opened alone
- **WHEN** only Measurements is open and a client without a token reads the shedding and the solar settings, then writes them
- **THEN** both reads answer 200 and both writes 401

#### Scenario: Restart from Network
- **WHEN** only Network is open and a client without a token posts to `installer/restart`
- **THEN** Nova restarts

#### Scenario: Host name and voltage
- **WHEN** Network is open and a client without a token puts a system document that carries `nominal_voltage_mv`
- **THEN** the response is 400 "invalid_body" and the voltage is unchanged

## ADDED Requirements

### Requirement: Input authorization is independent of page access
Only the two input POSTs SHALL accept a valid input token as authority. They SHALL require exactly one Authorization header with the Bearer scheme and the token, even on an open page. Missing, invalid, duplicate, revoked or installer credentials SHALL give 401 `unauthorized` before JSON validation. An unclaimed unit or one in recovery SHALL accept no reports. No report SHALL refresh a session or change PIN lockout.

#### Scenario: An open measurements page
- **WHEN** every selectable page is open and a malformed report arrives without a token or with a live installer bearer
- **THEN** each attempt gives 401 and the charger receives nothing

#### Scenario: No privilege escalation
- **WHEN** the input token is used to change installer limits, issue a token or obtain an installer grant
- **THEN** no installer privilege is granted and all three operations fail

### Requirement: One persistent input token
Only a live installer session on Access SHALL be able to inspect token status, issue, replace or revoke a token. Issue and revoke SHALL also require the current PIN under the existing throttling rules. A new token SHALL have 256 random bits, survive restart, PIN change and logout, and work until replaced, revoked or reset. Nova SHALL compare the verifier in constant time.

#### Scenario: Stolen session
- **WHEN** a caller with a session submits the wrong PIN to rotate the token
- **THEN** the attempt counts towards lockout and the old token stays valid

#### Scenario: No stale authorization
- **WHEN** A is replaced with B after a report was checked with A but before it commits
- **THEN** that report is refused, B works immediately and after restart, and A never works again

#### Scenario: Revocation during charging
- **WHEN** revocation commits while an HTTP meter feeds Nova
- **THEN** all later writes with that token fail and previously accepted readings age exactly as on sender silence, without an artificial refresh or removal of the dynamic limit

### Requirement: Token disclosure
Nova SHALL return a new secret once, only in the successful issue response with Cache-Control no-store. Neither token nor verifier SHALL appear in other responses, URLs, logs, debug output, telemetry or exported settings.

#### Scenario: Lost issue response
- **WHEN** issuance is committed and the client disconnects before receiving the token
- **THEN** status shows a configured token, the secret cannot be read back and the installer can replace it
