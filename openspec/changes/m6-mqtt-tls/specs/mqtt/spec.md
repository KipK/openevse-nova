## ADDED Requirements

### Requirement: The broker connection can be encrypted
With the option `tls` on, Nova SHALL connect to the broker only over a verified TLS connection, on the configured port, and SHALL send the MQTT CONNECT only once the broker is verified. With the option off, which is the default, the connection SHALL be as before. A failed encrypted connection SHALL never be followed by a clear one.

#### Scenario: Encrypted session
- **WHEN** the option is on and the broker presents a valid certificate for its name
- **THEN** Nova connects, and its state, measurements, commands and announcements work as on a clear connection

#### Scenario: Broker without TLS
- **WHEN** the option is on and the port answers in clear
- **THEN** the session is not established, no user or password is sent, and the status shows `tls_handshake`

#### Scenario: Update from an earlier version
- **WHEN** a unit with MQTT set up is updated to a version with this option
- **THEN** it connects as before and the option reads off

### Requirement: Trust comes from the stored certificate or the known authorities
When a broker certificate is stored, Nova SHALL trust only it, either as an authority or as the exact certificate that the broker presents. When none is stored, Nova SHALL trust the authorities of its image. An exact match SHALL be accepted without a check of its name and dates, provided that the broker proves that it holds its key.

#### Scenario: Private authority
- **WHEN** the certificate of a home authority is stored and the broker's certificate is signed by it and names the configured host
- **THEN** Nova connects

#### Scenario: Self-signed broker
- **WHEN** the stored certificate is the broker's own, self-signed, and the clock is unset
- **THEN** Nova connects

#### Scenario: Public certificate while another one is stored
- **WHEN** a home authority is stored and the broker presents a valid Let's Encrypt certificate
- **THEN** the connection is refused with `tls_certificate`

#### Scenario: Self-signed broker, nothing stored
- **WHEN** no certificate is stored and the broker presents a self-signed one
- **THEN** the connection is refused with `tls_certificate`

#### Scenario: Stored authority, wrong name
- **WHEN** the broker's certificate is signed by the stored authority but names another host
- **THEN** the connection is refused with `tls_certificate`

### Requirement: Encryption errors wait and are told apart
The MQTT status SHALL show `tls_certificate`, `tls_handshake` or `clock_not_set` for a failed encrypted connection. After `tls_certificate` or `tls_handshake` Nova SHALL wait 60 s before the next attempt. After `clock_not_set` it SHALL try again within 5 s of the clock being set.

#### Scenario: Wrong certificate for a day
- **WHEN** the broker presents a certificate that is refused for 24 h
- **THEN** Nova makes at most one attempt a minute, charging is unaffected and the free heap does not go down over time

#### Scenario: Clock set after the start
- **WHEN** Nova starts with the option on and the clock is set 40 s later
- **THEN** a connection attempt starts within 5 s of it

### Requirement: An encrypted session keeps the rules of MQTT
The bounds of a clear session on the last will, the flood of messages, the end for an update, the resume, the settings change and the factory reset SHALL hold for an encrypted one.

#### Scenario: Flood over TLS
- **WHEN** a charge runs, the encrypted broker sends 200 messages per second for 5 minutes, and the user sets mode Off
- **THEN** the worst gap between two RAPI frames stays below 2000 ms and the Off is stored within 1000 ms

#### Scenario: Message during a publish
- **WHEN** measurement messages arrive while Nova publishes its state, for one hour
- **THEN** the session is never lost and no message is read wrong

#### Scenario: Update beside an encrypted session
- **WHEN** an encrypted session and 2 event streams are open and an image is uploaded
- **THEN** the session ends, its memory is freed within 500 ms, and the upload is admitted
