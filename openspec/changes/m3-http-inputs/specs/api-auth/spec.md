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

### Requirement: PIN guessing is throttled
After 5 consecutive wrong PINs, Nova SHALL refuse every PIN check (login, PIN change, choice of the open pages, input token change, factory reset) for 30 s, doubling with each further failure up to 900 s, with 429 and Retry-After and without computing a hash. A correct PIN SHALL reset the count. Only one verification SHALL run at a time.

#### Scenario: Fifth wrong PIN
- **WHEN** 5 wrong PINs are submitted in a row
- **THEN** the next attempt within 30 s gets 429 with retry_after_s, even with the correct PIN

#### Scenario: Escalation
- **WHEN** a wrong PIN is submitted just after the 30 s lock ends
- **THEN** the next lock lasts 60 s

#### Scenario: Concurrent attempts
- **WHEN** a second login arrives while a verification is running
- **THEN** it gets 429 without starting a second hash

### Requirement: Three pages always ask for the password
Access, Electrical installation and Safety SHALL never be open. Their routes SHALL need a live session whatever is stored: the installer limits, the nominal voltage, `installer/controller`, the extra host names, badge management and RFID policy, the choice of the open pages, the password change, the input token status, issue and revocation, the factory reset and the debug console commands.

#### Scenario: Every other page open
- **WHEN** all ten pages that can be open are and a client without a token reads or writes `installer/limits`, `installer/voltage`, `installer/controller` or `installer/host-names`, or writes `installer/access`
- **THEN** each response is 401 "unauthorized" and nothing changes

#### Scenario: Stored choice with unknown pages
- **WHEN** the stored choice has every bit set, those of no known page included
- **THEN** the ten pages are open and the routes of the three others still answer 401

#### Scenario: Access stays private
- **WHEN** a client without a session tries to list, enroll or remove badges, change either RFID setting or reset access, even with every selectable page open
- **THEN** a claimed unit answers 401 and nothing changes

## ADDED Requirements

### Requirement: Input authorization is independent of page access
Only the two input POSTs SHALL accept a valid input token as authority. They SHALL require exactly one Authorization header with the Bearer scheme and the token, even on an open page. Missing, invalid, duplicate, revoked or installer credentials SHALL give 401 `unauthorized` before JSON validation. An unclaimed unit or one in recovery SHALL accept no reports. No report SHALL refresh a session or change PIN lockout.

#### Scenario: An open measurements page
- **WHEN** every selectable page is open and a malformed report arrives without a token or with a live installer bearer
- **THEN** each attempt gives 401 and the charger receives nothing

#### Scenario: No privilege escalation
- **WHEN** the input token is used to change installer limits, issue a token or send an installer command of a page that is not open
- **THEN** no installer privilege is granted and all three operations fail

### Requirement: One persistent input token
Only a live installer session on Access SHALL be able to inspect token status, issue, replace or revoke a token. Issue and revoke SHALL also require the current PIN under the existing throttling rules. A new token SHALL have 256 random bits, survive restart, PIN change and logout, and work until replaced, revoked or reset. Nova SHALL compare the verifier in constant time.

#### Scenario: Stolen session
- **WHEN** a caller with a session submits the wrong PIN to rotate the token
- **THEN** the attempt counts towards lockout and the old token stays valid

#### Scenario: No stale authorization
- **WHEN** A is replaced with B after the headers of a report with A arrived and before its body ended
- **THEN** that report is refused, B works immediately and after restart, and A never works again

#### Scenario: Revocation during charging
- **WHEN** revocation commits while an HTTP meter feeds Nova
- **THEN** all later writes with that token fail and previously accepted readings age exactly as on sender silence, without an artificial refresh or removal of the dynamic limit

### Requirement: Token disclosure
Nova SHALL return a new secret once, only in the successful issue response with Cache-Control no-store. Neither token nor verifier SHALL appear in other responses, URLs, logs, debug output, telemetry or exported settings.

#### Scenario: Lost issue response
- **WHEN** issuance is committed and the client disconnects before receiving the token
- **THEN** status shows a configured token, the secret cannot be read back and the installer can replace it
