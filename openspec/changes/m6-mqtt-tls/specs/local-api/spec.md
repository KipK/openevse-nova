## ADDED Requirements

### Requirement: The MQTT resource carries the encryption option
The installer MQTT resource SHALL report and store `tls` (boolean), and SHALL report `certificate_set`, whether a broker certificate is stored, a damaged one included. A PUT without `tls` SHALL keep the stored value. A PUT that turns `tls` off while a password is stored SHALL be refused without `password`.

#### Scenario: Earlier client
- **WHEN** a client PUTs the settings without `tls` while the option is on, with the same host and port
- **THEN** the option stays on

#### Scenario: Turned off without the password
- **WHEN** a password is stored, the option is on and a PUT turns it off without `password`
- **THEN** the response is 422 `invalid_field` naming `password`, nothing is stored, and no clear connection is opened

### Requirement: Broker certificate route
`PUT /api/v1/installer/mqtt/certificate` SHALL store one X.509 certificate sent in DER as `application/octet-stream`, at most 2048 B, and `DELETE` SHALL remove it, without a restart. Both SHALL answer 200 with `certificate_set`. On this route alone, a body up to 2048 B that is not JSON is taken. Nova SHALL refuse with 422 `invalid_field` a body that is not one certificate or whose key it cannot use, and with 413 a longer one, storing nothing.

#### Scenario: Certificate stored
- **WHEN** an installer session PUTs a valid certificate while the option is on
- **THEN** the response has `certificate_set` true, and Nova connects again with it

#### Scenario: Unsupported key
- **WHEN** the certificate has an Ed25519 key
- **THEN** the response is 422 `invalid_field` and the stored certificate is unchanged

#### Scenario: Text instead of DER
- **WHEN** the body is a PEM text
- **THEN** the response is 422 `invalid_field` and nothing is stored

#### Scenario: Client gone during the sending
- **WHEN** the client leaves before the end of the body
- **THEN** the stored certificate and the session to the broker are unchanged

### Requirement: Changes of the broker certificate are refused when they cannot be stored
A PUT or DELETE of the broker certificate SHALL be refused, changing nothing, with 409 `image_not_confirmed` before the image mark, and with 503 `busy` during a factory reset, once a restart is requested or while another MQTT change is being stored, and with 503 `storage_error` when the storage is read only. A PUT SHALL also get 503 `busy` without the memory for it. A store that fails SHALL answer 503 `storage_error`; the former certificate may then be lost, and a GET SHALL show it.

#### Scenario: Store and removal at once
- **WHEN** a DELETE arrives while a PUT is being stored
- **THEN** it gets 503 `busy` and the certificate of the PUT is stored whole

#### Scenario: Store asked while a restart waits
- **WHEN** a PUT arrives after a restart was requested and before the unit restarts
- **THEN** it gets 503 `busy`, and the former certificate is there after the restart

#### Scenario: Failed write
- **WHEN** the flash refuses the write of a second certificate
- **THEN** the response is 503 `storage_error` and `certificate_set` reads false

## MODIFIED Requirements

### Requirement: MQTT status names its connection state and last error
The `status` of the installer MQTT resource SHALL give the connection state as one of `disabled`, `waiting_network`, `connecting`, `connected`, `backoff` or `yielded` (a firmware upload or the download of a language ended the session), and the last error as one of `dns`, `tcp`, `timeout`, `refused_auth`, `refused`, `protocol`, `no_memory`, `tls_certificate`, `tls_handshake` or `clock_not_set`.

#### Scenario: Status during an upload
- **WHEN** an installer session reads the MQTT resource while a firmware upload runs
- **THEN** the connection state is `yielded`

#### Scenario: Status after a refused certificate
- **WHEN** the broker's certificate was refused and an installer session reads the MQTT resource
- **THEN** the last error is `tls_certificate`
