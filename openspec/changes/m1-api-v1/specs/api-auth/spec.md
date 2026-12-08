# Spec Delta

## Purpose

Defines who may do what through Nova's local interfaces: open user-level access on the LAN, an installer level protected by a hashed PIN with throttled guessing and short sessions, and installer-only controller commands that require an installer authorization.

## ADDED Requirements

### Requirement: User-level access is open on the LAN
Reading state, info and events, and submitting the six user charging commands, SHALL NOT require a credential. Installer resources SHALL require a valid installer session.

#### Scenario: User command without a token
- **WHEN** a same-origin client posts {"mode": "off"} without an Authorization header
- **THEN** the command is processed

#### Scenario: Installer resource without a token
- **WHEN** a client reads /api/v1/installer/config without an Authorization header
- **THEN** the response is 401 with code "unauthorized"

### Requirement: Installer PIN is stored as a salted password hash
The installer PIN SHALL be 6 to 32 printable ASCII characters and SHALL be stored only as PBKDF2-HMAC-SHA256 with a 16-byte random salt and a stored iteration count. Verification SHALL compare in constant time.

#### Scenario: PIN too short
- **WHEN** a PIN of 4 characters is submitted as a new PIN
- **THEN** it is refused with 422 and the stored credentials are unchanged

#### Scenario: Same PIN, different salt
- **WHEN** the same PIN is set on two units
- **THEN** the stored hashes differ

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
After 5 consecutive wrong PINs, Nova SHALL refuse every PIN attempt for 30 s, doubling with each further failure up to 900 s, with 429 and Retry-After and without computing a hash. A correct PIN SHALL reset the count. Only one verification SHALL run at a time.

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
While no PIN is stored, POST /api/v1/auth/pin SHALL set the first PIN without a session, and installer resources SHALL answer 409 "pin_not_set". Once a PIN is stored, changing it SHALL require a session and the current PIN, and SHALL revoke every session.

#### Scenario: Claim a fresh unit
- **WHEN** a client posts {"new_pin": "482916"} on a unit without a PIN
- **THEN** the PIN is stored and the state reports pin_set true

#### Scenario: Claim attempt on a claimed unit
- **WHEN** a client without a session posts a new PIN on a unit with a PIN
- **THEN** the response is 401 and the PIN is unchanged

#### Scenario: Change with a stolen token
- **WHEN** a session posts a new PIN with a wrong current_pin
- **THEN** the response is 401, the failure counts toward the lockout, and the PIN is unchanged

### Requirement: Installer controller commands need an installer grant
Persistent controller current and hardware-maximum commands SHALL be representable only as installer commands, and encoding one SHALL require an unexpired grant issued from a live installer session. No build option SHALL make them part of normal commands.

#### Scenario: Expired grant
- **WHEN** an installer command is encoded with a grant whose expiry has passed
- **THEN** no frame is produced and an error is returned

#### Scenario: Normal commands
- **WHEN** the normal command type is inspected in any build configuration
- **THEN** it has no persistent current or hardware-maximum variant

#### Scenario: Grant outside a session
- **WHEN** a grant is requested with an expired or unknown token
- **THEN** none is issued
