## ADDED Requirements

### Requirement: The MQTT resource carries the encryption option
The installer MQTT resource SHALL report and store `tls` (boolean), and SHALL report `certificate_sha256`, the fingerprint of the stored broker certificate, or `null`. A PUT without `tls` SHALL keep the stored value. A PUT that turns `tls` off while a password is stored SHALL be refused without `password`.

#### Scenario: Earlier client
- **WHEN** a client PUTs the settings without `tls` while the option is on, with the same host and port
- **THEN** the option stays on

#### Scenario: Turned off without the password
- **WHEN** a password is stored, the option is on and a PUT turns it off without `password`
- **THEN** the response is 422 `invalid_field` naming `password`, nothing is stored, and no clear connection is opened

### Requirement: Broker certificate route
`PUT /api/v1/installer/mqtt/certificate` SHALL store one X.509 certificate sent in DER as `application/octet-stream`, at most 2048 B, and `DELETE` SHALL remove it. Both SHALL need an installer session, even while the MQTT page is open, and SHALL apply without a restart. Both SHALL answer 200 with `certificate_sha256`, `null` after a removal. Nova SHALL refuse with 422 `invalid_field` a body that is not one certificate or whose key it cannot use, and with 413 a longer one, storing nothing.

#### Scenario: Certificate stored
- **WHEN** an installer session PUTs a valid certificate while the option is on
- **THEN** the response gives its fingerprint, and Nova connects again with it

#### Scenario: Open page without a session
- **WHEN** the MQTT page is open and a client without a session PUTs a certificate
- **THEN** the response is 401 `unauthorized` and nothing is stored

#### Scenario: Unsupported key
- **WHEN** the certificate has an Ed25519 key
- **THEN** the response is 422 `invalid_field` and the stored certificate is unchanged

#### Scenario: Text instead of DER
- **WHEN** the body is a PEM text
- **THEN** the response is 422 `invalid_field` and nothing is stored

## MODIFIED Requirements

### Requirement: MQTT status names its connection state and last error
The `status` of the installer MQTT resource SHALL give the connection state as one of `disabled`, `waiting_network`, `connecting`, `connected`, `backoff` or `yielded` (a firmware upload ended the session), and the last error as one of `dns`, `tcp`, `timeout`, `refused_auth`, `refused`, `protocol`, `no_memory`, `tls_certificate`, `tls_handshake` or `clock_not_set`.

#### Scenario: Status during an upload
- **WHEN** an installer session reads the MQTT resource while a firmware upload runs
- **THEN** the connection state is `yielded`

#### Scenario: Status after a refused certificate
- **WHEN** the broker's certificate was refused and an installer session reads the MQTT resource
- **THEN** the last error is `tls_certificate`
