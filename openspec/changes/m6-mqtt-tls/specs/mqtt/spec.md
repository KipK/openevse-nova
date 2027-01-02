## ADDED Requirements

### Requirement: The broker connection can be encrypted
With the option `tls` on, Nova SHALL connect to the broker only over a verified TLS connection, on the configured port, and SHALL send the MQTT CONNECT only once the broker is verified. With the option off, which is the default, the connection SHALL be as before. A failed encrypted connection SHALL never be followed by a clear one.

#### Scenario: Encrypted session
- **WHEN** the option is on and the broker presents a valid certificate for its name
- **THEN** Nova connects, and its state, measurements, commands and announcements work as on a clear connection

#### Scenario: Broker without TLS
- **WHEN** the option is on and the broker closes the connection because its port is in clear
- **THEN** no user or password is sent, and the status shows `tls_handshake`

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

### Requirement: A change of the certificate ends the session
When a broker certificate is stored or removed, or its store fails after the former one was erased, Nova SHALL act as after a change of the MQTT settings: it SHALL clear the readings, end the session or the attempt under way, and read the certificate again for the next one. It SHALL accept no reading or command from the former session afterwards.

#### Scenario: Replaced while connected
- **WHEN** a certificate that does not match the broker is stored during an encrypted session that carries grid power and commands
- **THEN** the session ends within 1 s, no later message of it changes a reading or the charge, and the next attempt is refused with `tls_certificate`

#### Scenario: Removed during a handshake
- **WHEN** the certificate is removed while Nova verifies a broker that it alone made trusted
- **THEN** no CONNECT is sent with the former certificate, and the next attempt is refused

### Requirement: Encryption errors wait and are told apart
The MQTT status SHALL show `tls_certificate`, `tls_handshake` or `clock_not_set` for a failed encrypted connection. After `tls_certificate` or `clock_not_set` Nova SHALL wait 60 s before the next attempt, or try within 5 s of the clock being set if that comes first after `clock_not_set`. After any other failure, a handshake cut included, the usual delays SHALL apply.

#### Scenario: Wrong certificate for a day
- **WHEN** the broker presents a certificate that is refused for 24 h
- **THEN** Nova makes at most one attempt a minute, charging is unaffected and the free heap does not go down over time

#### Scenario: Clock set after the start
- **WHEN** Nova starts with the option on, a certificate whose dates must be checked, and the clock is set 40 s later
- **THEN** a connection attempt starts within 5 s of it

#### Scenario: House without a clock
- **WHEN** the clock is never set, and the broker presents another certificate than the stored one, then the stored one again
- **THEN** Nova connects within 75 s of the return of the right certificate

#### Scenario: Broker that restarts during a handshake
- **WHEN** a session open for 10 minutes is lost, the next handshake is cut, and the broker answers again 3 s later
- **THEN** Nova connects within 10 s of it

### Requirement: No connection at a bad moment
Nova SHALL open no encrypted connection while the running image is not confirmed, and SHALL start no broker connection, clear or encrypted, once a restart is requested. The first encrypted attempt SHALL start within 5 s of the confirmation.

#### Scenario: Broker that resets Nova
- **WHEN** Nova resets by itself, by a panic or its watchdog, during an encrypted attempt or the first 60 s of its session
- **THEN** after the start no encrypted attempt is made for 5 minutes, or until new MQTT settings or a new certificate are stored, and the log says so; a requested restart, an update and a power cut cause no such wait (a short dip of the supply may)

#### Scenario: Faulty broker after an update
- **WHEN** Nova starts a new image with the option on, and the broker is one that could make it reset
- **THEN** no connection to it is opened before the image is confirmed, and the former version does not come back

#### Scenario: Restart requested
- **WHEN** an Off is given, a restart is requested, and an attempt would be due before it
- **THEN** no connection is opened and Nova restarts in mode Off

### Requirement: An encrypted session keeps the rules of MQTT
The bounds of a clear session on the last will, the flood of messages, the end for an update, the resume, the settings change and the factory reset SHALL hold for an encrypted one. While a connection opens, the bounds of "A handshake never delays the charger" SHALL apply.

#### Scenario: Flood over TLS
- **WHEN** a charge runs, the encrypted broker sends 200 messages per second for 5 minutes, and the user sets mode Off
- **THEN** the worst gap between two RAPI frames stays below 2000 ms and the Off is stored within 1000 ms

#### Scenario: Message during a publish
- **WHEN** measurement messages arrive while Nova publishes its state, for one hour
- **THEN** the session is never lost and no message is read wrong

#### Scenario: Publish during a keepalive
- **WHEN** a publish is due while Nova is sending its PINGREQ
- **THEN** both reach the broker and the session stays open

#### Scenario: Overrun signal during a handshake
- **WHEN** the overrun signal comes over HTTP while Nova verifies the broker on a single-core board
- **THEN** it acts at most 1200 ms later than without the handshake

## MODIFIED Requirements

### Requirement: A firmware upload ends the MQTT session until the restart
Once a firmware upload has passed its authorization and step-up PIN checks, and before it takes its memory, Nova SHALL end the MQTT session without a normal disconnect, so that the broker publishes the last will, and SHALL free its memory within 2000 ms, or else refuse the upload as busy. While the upload runs, and after it succeeded until the restart, Nova SHALL make no MQTT attempt and SHALL report the connection state `yielded`. The readings SHALL keep their receive times.

#### Scenario: Upload with MQTT disabled
- **WHEN** MQTT is disabled and the installer uploads a firmware image beside 2 event streams
- **THEN** the upload is admitted without waiting for MQTT

#### Scenario: Upload while connected
- **WHEN** MQTT is connected and the installer uploads a firmware image
- **THEN** the session ends before the upload is admitted, the status shows `yielded`, the broker publishes `offline` on `<base>/availability` within 5 s, no MQTT attempt is made until the restart, and the grid power reading keeps its receive time

#### Scenario: Upload during an encrypted handshake
- **WHEN** Nova verifies a broker with P-384 certificates and the installer uploads a firmware image beside 2 event streams
- **THEN** the handshake ends, its memory is freed within 2000 ms, and the upload is admitted
