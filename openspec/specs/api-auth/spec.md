# api-auth Specification

## Purpose

Defines who may do what through Nova's local interfaces: open user-level access on the LAN, an installer level protected by a hashed PIN with throttled guessing and short sessions, and installer-only controller commands that require an installer authorization.

## Requirements

### Requirement: User-level access is open on the LAN
Reading state, info, events and the schedule, changing the schedule, and submitting the user charging commands (mode, limits, pause, resume, Boost) SHALL NOT require a credential. Installer resources SHALL require a valid installer session.

#### Scenario: User command without a token
- **WHEN** a same-origin client posts {"mode": "off"} without an Authorization header
- **THEN** the command is processed

#### Scenario: Installer resource without a token
- **WHEN** a client reads /api/v1/installer/limits without an Authorization header
- **THEN** the response is 401 with code "unauthorized"

#### Scenario: Schedule without a token
- **WHEN** a same-origin client puts a valid schedule without an Authorization header
- **THEN** the schedule is stored

### Requirement: Installer PIN is stored as a salted password hash
The installer PIN SHALL be 6 to 32 printable ASCII characters and SHALL be stored only as PBKDF2-HMAC-SHA256 with a 16-byte random salt and a stored iteration count. Verification SHALL compare in constant time.

#### Scenario: PIN too short
- **WHEN** a PIN of 4 characters is submitted as a new PIN
- **THEN** it is refused with 422 and the stored credentials are unchanged

#### Scenario: Same PIN, different salt
- **WHEN** the same PIN is set on two units
- **THEN** the stored hashes differ

### Requirement: PIN hashing never blocks charging control
PIN verification SHALL run only on the network side, in steps of at most 1000 iterations separated by a yield, and SHALL hold no lock shared with the charging control loop while a step runs.

#### Scenario: Login during a charge
- **WHEN** a login runs while the charger is controlling a charge
- **THEN** the control loop keeps its period and every control frame is sent on time

### Requirement: Login issues a short-lived bearer session
A correct PIN SHALL yield a random 128-bit token used as an Authorization bearer header, never a cookie. A session SHALL expire after 600 s idle or 3600 s total, at most 2 SHALL exist, and a restart SHALL end all of them.

#### Scenario: Idle expiry
- **WHEN** an installer token is unused for 601 s
- **THEN** the next installer request with it gets 401

#### Scenario: Third login
- **WHEN** two sessions exist and a third login succeeds
- **THEN** the oldest session is revoked

#### Scenario: Logout
- **WHEN** a session posts to /api/v1/auth/logout
- **THEN** its token gets 401 afterwards

### Requirement: PIN guessing is throttled
After 5 consecutive wrong PINs, Nova SHALL refuse every PIN check (login, PIN change, factory reset) for 30 s, doubling with each further failure up to 900 s, with 429 and Retry-After and without computing a hash. A correct PIN SHALL reset the count. Only one verification SHALL run at a time.

#### Scenario: Fifth wrong PIN
- **WHEN** 5 wrong PINs are submitted in a row
- **THEN** the next attempt within 30 s gets 429 with retry_after_s, even with the correct PIN

#### Scenario: Escalation
- **WHEN** a wrong PIN is submitted just after the 30 s lock ends
- **THEN** the next lock lasts 60 s

#### Scenario: Concurrent attempts
- **WHEN** a second login arrives while a verification is running
- **THEN** it gets 429 without starting a second hash

### Requirement: First PIN on an unclaimed unit
While unclaimed, POST /api/v1/auth/pin SHALL set the first PIN without a session, and the unit SHALL count as claimed from the moment the first claim is accepted for writing. Installer resources SHALL answer 409 "pin_not_set" until then. Changing a stored PIN SHALL require a session and the current PIN, and SHALL revoke every session.

#### Scenario: Claim a fresh unit
- **WHEN** a client posts {"new_pin": "482916"} on an unclaimed unit
- **THEN** the PIN is stored and the state reports pin_status "claimed"

#### Scenario: Concurrent claims
- **WHEN** two first-PIN requests arrive while the first one's write is still in progress
- **THEN** the second gets 409 "pin_already_set"

#### Scenario: Claim attempt on a claimed unit
- **WHEN** a client without a session posts a new PIN on a claimed unit, with or without `current_pin`
- **THEN** the response is 401 and the PIN is unchanged

#### Scenario: Change with a stolen token
- **WHEN** a session posts a new PIN with a wrong current_pin
- **THEN** the response is 401, the failure counts toward the lockout, and the PIN is unchanged

### Requirement: Recovery-required units refuse every PIN operation
When the PIN status is "recovery_required", login and every PIN operation SHALL be refused with 409 "recovery_required", and no request SHALL be able to set a new PIN.

#### Scenario: Claim on a unit with lost credentials
- **WHEN** a client posts a first PIN on a commissioned unit whose credentials record is unreadable
- **THEN** the response is 409 "recovery_required" and nothing is stored

### Requirement: Installer controller commands need an installer grant
Persistent controller current, hardware maximum, heartbeat-acknowledge and cable detection commands SHALL be representable only as installer commands. Encoding one SHALL consume an unexpired grant that only the auth module can create, from a live installer session, valid for at most 10 s. No build option SHALL add them to normal commands.

#### Scenario: Expired grant
- **WHEN** an installer command is encoded with a grant whose expiry has passed
- **THEN** no frame is produced and an error is returned

#### Scenario: Normal commands
- **WHEN** the normal command type is inspected in any build configuration
- **THEN** it has no persistent current, hardware maximum or heartbeat-acknowledge variant, and cannot turn the cable detection on or off

#### Scenario: Grant outside a session
- **WHEN** a grant is requested with an expired or unknown token
- **THEN** none is issued

#### Scenario: Grant created elsewhere
- **WHEN** code in any workspace crate other than the auth module creates a grant
- **THEN** the build fails
