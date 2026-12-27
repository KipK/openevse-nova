## ADDED Requirements

### Requirement: An upload on an open Firmware page needs no password
While Firmware is an open page, an upload SHALL need neither the session nor the `Nova-Installer-Pin` header, and SHALL NOT read them, with `confirm=foreign-image` or without. Every other check SHALL stay, the confirmation and the vehicle checks included.

#### Scenario: Nova image on an open page
- **WHEN** Firmware is open, no vehicle charges, and a client without a token posts a Nova image
- **THEN** the image is written, validated and switched, and the response is 202

#### Scenario: Another firmware on an open page
- **WHEN** Firmware is open, no vehicle is connected, and a client without a token posts an upstream image with `confirm=foreign-image`
- **THEN** the image is written, validated and switched, and the response is 202

#### Scenario: Another firmware with a vehicle
- **WHEN** Firmware is open, a vehicle is connected, and a client without a token posts an upstream image with `confirm=foreign-image`
- **THEN** the response is 409 `vehicle_connected` and nothing is switched

#### Scenario: Another firmware without the confirmation
- **WHEN** Firmware is open and a client without a token posts an upstream image without `confirm=foreign-image`
- **THEN** the response is 409 "confirmation_required" and no flash sector was erased

#### Scenario: Lockout
- **WHEN** Firmware is open and wrong passwords have put the login into lockout
- **THEN** an upload is still accepted

## MODIFIED Requirements

### Requirement: Firmware upload is an installer-only raw-body request
The firmware SHALL accept a firmware image only as `POST /api/v1/installer/firmware` with an installer session or on an open Firmware page, `Content-Type: application/octet-stream` and a `Content-Length`. Other media types SHALL get 415, a missing length 411 `length_required`, and a missing or invalid session 401 while Firmware is not open. The 1024 B body bound of other routes SHALL NOT apply to this route.

#### Scenario: Upload without a session
- **WHEN** Firmware is not open and a client posts a valid image without a Bearer token
- **THEN** the response is 401 `unauthorized`, the connection is closed, and no flash operation runs

#### Scenario: Multipart upload
- **WHEN** an installer posts the image as `multipart/form-data`
- **THEN** the response is 415 `unsupported_media_type`, the connection is closed, and nothing is written

#### Scenario: Chunked upload
- **WHEN** an installer posts the image with `Transfer-Encoding: chunked` and no `Content-Length`
- **THEN** the response is 400 `invalid_body` and nothing is written

### Requirement: Every upload carries the installer PIN again
Except on an open Firmware page, an upload SHALL carry the installer PIN, base64-encoded, in the `Nova-Installer-Pin` header in addition to the session. A missing or undecodable header SHALL get 401 `pin_required`. A wrong PIN SHALL get 401 `wrong_pin` and count toward the same lockout as a login, and SHALL get 429 `locked_out` while that lockout or another PIN verification runs.

#### Scenario: Valid session without the PIN
- **WHEN** Firmware is not open and an installer with a valid session posts an image without the `Nova-Installer-Pin` header
- **THEN** the response is 401 `pin_required`, no failed attempt is counted, and nothing is written

#### Scenario: Wrong PIN
- **WHEN** an installer with a valid session posts an image with a wrong PIN
- **THEN** the response is 401 `wrong_pin`, one failed attempt is counted in the login lockout, and nothing is written

#### Scenario: Lockout shared with login
- **WHEN** failed logins have put the installer PIN into lockout and an installer posts an image with the right PIN
- **THEN** the response is 429 `locked_out` with `Retry-After`, and nothing is written
