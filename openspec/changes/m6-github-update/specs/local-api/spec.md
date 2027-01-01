## ADDED Requirements

### Requirement: Download route of a published version
`POST /api/v1/installer/firmware/download` SHALL take a JSON body with the single member `version`, and the session and PIN rules of the firmware upload. A success SHALL answer as an upload does, after the switch. The contract SHALL list the route, without a change of `api_version`.

#### Scenario: Success
- **WHEN** an installer asks for `v1.2.0` with the PIN and the download completes
- **THEN** the response is 202 with `project`, the `version` of the image, which ends with `+v1.2.0`, and `foreign` false, and the unit restarts

#### Scenario: Without a session
- **WHEN** Firmware is not open and a client without a session asks for a download
- **THEN** the response is 401 `unauthorized` and no connection is opened

#### Scenario: Unknown member
- **WHEN** the body has a member `url`
- **THEN** the response is 400 `invalid_body`

### Requirement: Download failures have named reasons
A download that cannot be fetched SHALL be answered 502 `download_failed` with a `reason` among `dns`, `tcp`, `timeout`, `tls_certificate`, `tls_handshake`, `not_published` and `http`: that of the last connection, or `timeout` when the 300 s are over. Without the time it SHALL be refused with 409 `clock_not_set` before anything else is started. No answer SHALL hold what the site sent.

#### Scenario: Version not published
- **WHEN** the site answers 404
- **THEN** the response is 502 `download_failed` with the reason `not_published`, and nothing was erased

#### Scenario: Three cuts
- **WHEN** the site cuts three connections in a row once open, without a new sector
- **THEN** the response is 502 `download_failed` with the reason `tcp`, and the running version goes on

#### Scenario: No clock
- **WHEN** the wall clock is unset
- **THEN** the response is 409 `clock_not_set`, no hold is taken and MQTT stays connected

### Requirement: A download short of memory or cut by a restart is busy
A download that ends because the memory for its connection is refused, the first one or the last of those tried again, or because a restart or a factory reset was asked, SHALL be answered 503 `busy`.

#### Scenario: Memory short
- **WHEN** the free heap cannot hold the encrypted connection beside the update
- **THEN** the response is 503 `busy`, nothing was erased, the hold is released and MQTT comes back

### Requirement: Info gives the time of the running image
`GET /api/v1/info` and the `info` message SHALL include `build_unix_s`, the Unix time of the commit that the running image was built from. The contract SHALL list it, without a change of `api_version`.

#### Scenario: Two images in order
- **WHEN** two images are built from a commit and from a later one of the main branch
- **THEN** each one reports the time of its commit, and the second time is not lower than the first
