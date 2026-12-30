# api-auth Specification

## Purpose

Defines who may do what through Nova's local interfaces: open user-level access on the LAN, an installer level protected by a hashed PIN with throttled guessing and short sessions, and installer-only controller commands that require an installer authorization.

## Requirements

### Requirement: User-level access is open on the LAN
Reading state, info, events and the schedule, and submitting the user charging commands (mode, limits, pause, resume, Boost) SHALL NOT require a credential. Changing the schedule and the installer resources SHALL require a valid installer session, unless a page they belong to is open.

#### Scenario: User command without a token
- **WHEN** a same-origin client posts {"mode": "off"} without an Authorization header
- **THEN** the command is processed

#### Scenario: Installer resource without a token
- **WHEN** a client reads /api/v1/installer/limits without an Authorization header
- **THEN** the response is 401 with code "unauthorized"

#### Scenario: Schedule without a token
- **WHEN** Schedule is open, as by default, and a same-origin client puts a valid schedule without an Authorization header
- **THEN** the schedule is stored

#### Scenario: Schedule protected
- **WHEN** Schedule is not open and a client puts the schedule without an Authorization header
- **THEN** the response is 401 and the schedule is unchanged; reading it and the charge commands still work without a token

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
Persistent controller current, hardware maximum, heartbeat-acknowledge, cable detection, service level, safety check, boot lock, current calibration, display type, fault counter and restart commands SHALL be representable only as installer commands. Encoding one SHALL consume an unexpired grant that only the auth module can create, for that command, from a live installer session or while a page of the command is open, valid for at most 10 s. No build option SHALL add them to normal commands.

#### Scenario: Expired grant
- **WHEN** an installer command is encoded with a grant whose expiry has passed
- **THEN** no frame is produced and an error is returned

#### Scenario: Normal commands
- **WHEN** the normal command type is inspected in any build configuration
- **THEN** it has no persistent current, hardware maximum or heartbeat-acknowledge variant, and cannot turn the cable detection, a safety check or the boot lock on or off

#### Scenario: Grant outside a session
- **WHEN** a grant is requested with an expired or unknown token, for a command whose page is not open
- **THEN** none is issued

#### Scenario: Grant for a command of another page
- **WHEN** all nine pages are open and a grant is requested without a session for the hardware maximum, the cable detection, a safety check or the fault counters
- **THEN** none is issued

#### Scenario: Grant for a command of an open page
- **WHEN** only Firmware is open and grants are requested without a session for the restart and for the calibration
- **THEN** the first is issued and the second is not

#### Scenario: Grant created elsewhere
- **WHEN** code in any workspace crate other than the auth module creates a grant
- **THEN** the build fails

### Requirement: The installer chooses which pages ask for the password
Nova SHALL keep a set of open pages among Schedule, Solar, Load shedding, Vehicle, Network, MQTT, Measurements, Energy counter, Light and screen, and Firmware. By default only Schedule SHALL be open. The routes of an open page SHALL need no session: where another requirement asks for an installer session on such a route, the open page stands for it.

#### Scenario: Load shedding opened
- **WHEN** Load shedding is open and a client without a token puts valid shedding settings
- **THEN** they are stored, and `installer/mqtt` still answers 401 to that client

#### Scenario: Updated unit
- **WHEN** a unit with a password is updated from an image without this choice
- **THEN** Schedule is open and every other page needs a session

#### Scenario: Page closed again
- **WHEN** Solar is taken out of the open pages and a client without a token puts solar settings
- **THEN** the response is 401 "unauthorized" and nothing changes

#### Scenario: Old token on an open page
- **WHEN** a client sends an expired token to a route of an open page
- **THEN** the request is processed as without a token

#### Scenario: Light on an updated unit
- **WHEN** a unit whose nine other pages were open is updated to an image with the page Light and screen, and a client without a token reads or writes `installer/led` or `installer/display-text`
- **THEN** each response is 401 "unauthorized", and the nine pages stay open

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

### Requirement: Open pages need a password that Nova knows
On a unit without a password, no page but Schedule SHALL be open. With credentials unreadable or lost, none SHALL be. Otherwise the choice SHALL count the same on the home network and through the access point.

#### Scenario: No password yet
- **WHEN** the unit has no installer password and a client on the access point posts an image without a token
- **THEN** the response is 409 "pin_not_set" and no flash operation runs

#### Scenario: Lost credentials
- **WHEN** the credentials record is unreadable and a client puts a schedule or posts an image, on the home network or on the access point
- **THEN** each response is 409 "recovery_required" and nothing changes, and a read of the schedule answers 200

#### Scenario: Through the access point
- **WHEN** a password is set, Firmware is open and a client on the access point posts to `installer/restart` without a token
- **THEN** Nova restarts

### Requirement: An open page refuses other web sites
On every route that can be open, Nova SHALL refuse a Host that is not allowed, an Origin that is not allowed or is `null`, and a write with another media type, before it interprets the body, whether the page is open or not. No GET SHALL store anything, or send the controller a command that changes something.

#### Scenario: Write from another site
- **WHEN** every page that can be open is open, and a browser page of http://evil.example sends a write to each of their routes
- **THEN** every response is 403 "origin_rejected" and nothing changes

#### Scenario: Firmware from another site
- **WHEN** Firmware is open and a request with Origin `null` posts an image
- **THEN** the response is 403 and no flash operation runs

#### Scenario: Name of another site
- **WHEN** every page that can be open is open, and a client without a token tries to add "evil.example" to the names that Nova accepts
- **THEN** the response is 401, and a request with Host "evil.example" is still refused

#### Scenario: Another port of the same name
- **WHEN** a browser page of another port of an allowed name asks with `OPTIONS` to write to an open page
- **THEN** the response is 405 without any CORS header

### Requirement: Changing the open pages asks for the current password
A change of the open pages SHALL need a session and the current password, under the same lockout and in the same slot as a password change. It SHALL apply once stored, and SHALL end no session. A password change SHALL keep the open pages.

#### Scenario: Stolen token
- **WHEN** a session asks to open Firmware with a wrong password
- **THEN** the response is 401 "wrong_pin", the failure counts toward the lockout, and Firmware stays closed

#### Scenario: Password changed
- **WHEN** Solar is open and the password is changed
- **THEN** every session is revoked and Solar is still open

#### Scenario: Two changes at once
- **WHEN** a change of the open pages arrives while a password change is being stored
- **THEN** it gets 429 and neither change is lost

### Requirement: Installer commands come only from an installer request
An installer command SHALL come only from a request with a live installer session, or from a request on an open page for a command of that page: the restart for Firmware, the display type for Light and screen, the calibration for Energy counter, no other. None SHALL be reachable from MQTT, the routes open to all, the debug console or an automatic decision. The debug console keeps its own controller restart, by its own rules.

#### Scenario: From MQTT
- **WHEN** any message is received on any MQTT topic
- **THEN** no installer command is sent

#### Scenario: Session ended before the request
- **WHEN** the installer session has expired, and the page of the command is not open
- **THEN** the response is 401 and nothing is sent

#### Scenario: Calibration on an open page
- **WHEN** Energy counter is open and a client without a token sets the calibration, then turns a safety check off
- **THEN** the calibration is written, and the second response is 401 and sends nothing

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
