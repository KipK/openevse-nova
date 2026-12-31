## MODIFIED Requirements

### Requirement: Firmware upload is an installer-only raw-body request
An image sent by a client SHALL be accepted only as `POST /api/v1/installer/firmware` with an installer session or on an open Firmware page, `Content-Type: application/octet-stream` and a `Content-Length`. Other media types SHALL get 415, a missing length 411 `length_required`, and a missing or invalid session 401 while Firmware is not open. The 1024 B body bound of other routes SHALL NOT apply to this route.

#### Scenario: Upload without a session
- **WHEN** Firmware is not open and a client posts a valid image without a Bearer token
- **THEN** the response is 401 `unauthorized`, the connection is closed, and no flash operation runs

#### Scenario: Multipart upload
- **WHEN** an installer posts the image as `multipart/form-data`
- **THEN** the response is 415 `unsupported_media_type`, the connection is closed, and nothing is written

#### Scenario: Chunked upload
- **WHEN** an installer posts the image with `Transfer-Encoding: chunked` and no `Content-Length`
- **THEN** the response is 400 `invalid_body` and nothing is written
