# tls-client Specification

## ADDED Requirements

### Requirement: One TLS profile
Nova SHALL open outgoing encrypted connections with TLS 1.3 only, the cipher suite `TLS_AES_128_GCM_SHA256` and a key exchange on P-256. It SHALL accept certificates signed by RSA keys of 2048 to 4096 bits (PKCS#1 v1.5 with SHA-256, SHA-384 or SHA-512, or PSS with SHA-256) or by ECDSA P-256 or P-384 keys with SHA-256 or SHA-384, and no other. The exact certificate stored for a server is the exception: only its key has to be of one of these kinds.

#### Scenario: Server limited to TLS 1.2
- **WHEN** Nova connects to a server that offers TLS 1.2 only
- **THEN** the connection ends with `tls_handshake` and no application data is sent

#### Scenario: P-384 chain
- **WHEN** the server's P-256 certificate is signed with SHA-384 by the P-384 key of a trusted authority
- **THEN** the connection opens

#### Scenario: Unsupported signature
- **WHEN** a certificate of the chain is signed with SHA-1, or by an Ed25519 key
- **THEN** the connection ends with `tls_certificate`

### Requirement: Nothing is sent to a server that has not proven itself
Nova SHALL send no application data unless, in this very connection, the server has sent its certificate and the proof that it holds the key, and both were accepted.

#### Scenario: Server recorded earlier
- **WHEN** the messages of an earlier connection are played back to a new one
- **THEN** the connection ends with an error and no application data is sent

#### Scenario: Generator not ready
- **WHEN** a connection is asked for while no random bytes can be drawn
- **THEN** nothing is sent to the server and the connection fails

#### Scenario: Server that sends no certificate
- **WHEN** a server ends its handshake without a certificate or without the proof of its key
- **THEN** the connection ends with `tls_handshake` and no application data is sent

#### Scenario: Record in clear in an open session
- **WHEN** a record in clear is injected into an open connection, a close notice included
- **THEN** the connection ends, and the unit does not reset
- **AND** a session ticket in clear is the exception: it is passed over, changes no key and gives nothing to the caller

### Requirement: The server is always verified
Before it sends any application data, Nova SHALL verify that the server holds the private key of its certificate. Unless that certificate is the exact one stored for this server, Nova SHALL also verify that it leads to an authority trusted for that connection, that every certificate sent by the server and used on that path is within its dates, and that the certificate is not limited to another use than a server and names the host that was asked for among its alternative names.

#### Scenario: Valid server
- **WHEN** the chain leads to a trusted authority and the certificate names the host
- **THEN** the connection opens

#### Scenario: Another host name
- **WHEN** the certificate is valid but names another host
- **THEN** the connection ends with `tls_certificate` and no application data is sent

#### Scenario: Name in the common name only
- **WHEN** the certificate names the host only in its common name, without alternative names
- **THEN** the connection ends with `tls_certificate`

#### Scenario: Expired certificate
- **WHEN** Nova's clock is after the end date of the server's certificate
- **THEN** the connection ends with `tls_certificate`

#### Scenario: Unknown authority
- **WHEN** the chain leads to an authority that is not trusted for that connection
- **THEN** the connection ends with `tls_certificate`

#### Scenario: Copied certificate
- **WHEN** a server presents the valid certificate of the host without holding its private key
- **THEN** the connection ends with `tls_handshake`

#### Scenario: Broker reached by address
- **WHEN** the host is an IPv4 address and the certificate lists that address among its alternative names
- **THEN** the connection opens

### Requirement: The verification cannot be turned off
No setting, route or image that can be shipped SHALL turn the verification of the server off. The only other proof accepted SHALL be the exact certificate that an installer stored for that server.

#### Scenario: Release image
- **WHEN** a client looks for a setting or a route of a release image that accepts any certificate
- **THEN** there is none

### Requirement: No encrypted connection without the time
While the wall clock is unset, Nova SHALL accept no server whose certificate dates must be checked, SHALL send it no application data, and SHALL report `clock_not_set`.

#### Scenario: Start without a time server
- **WHEN** Nova has started, no time server has answered, and a connection is asked for
- **THEN** the connection does not open and the error is `clock_not_set`

#### Scenario: Time received
- **WHEN** the clock is set afterwards and the connection is asked for again
- **THEN** the connection opens

### Requirement: A connection has a bounded cost
At most one TLS connection SHALL exist at a time, and a second one SHALL be refused at once with `busy`. A connection SHALL take at most 16,384 B of heap, TCP buffers included, and SHALL be refused with `no_memory` when less than the HTTP heap floor would stay free. Between two connections of one use its buffers MAY stay; after that use TLS SHALL hold no heap.

#### Scenario: Second connection
- **WHEN** a connection is open and another one is asked for
- **THEN** the second one is refused with `busy` and the first one goes on

#### Scenario: Low heap
- **WHEN** opening a connection would leave less than 32,768 B free
- **THEN** it is refused with `no_memory`, what was taken is freed, and the unit does not reset

#### Scenario: Repeated failures
- **WHEN** 50 connections in a row fail at different steps of the handshake
- **THEN** the free heap returns to its value before the first one, and MQTT and the badge reader work as before

### Requirement: Oversized data ends the connection
A record or a handshake message that does not fit the 6,144 B reception buffer SHALL end the connection with an error. A connection cut without a TLS close SHALL be reported as an error, never as the end of the data.

#### Scenario: Long chain
- **WHEN** a server sends 9,000 B of certificates
- **THEN** the connection ends with `tls_handshake`, and Nova goes on working

#### Scenario: Cut in the middle of an answer
- **WHEN** the TCP connection closes without a TLS close
- **THEN** the caller gets an error

#### Scenario: Malformed records
- **WHEN** a server sends random or truncated records at any step
- **THEN** the connection ends with an error, and Nova neither panics nor resets

#### Scenario: Unexpected encrypted message
- **WHEN** a server sends a correctly encrypted record that holds no content type, an empty handshake message or a handshake message out of place, before or after the handshake
- **THEN** the connection ends with an error, and Nova neither panics nor resets
- **AND** a handshake record with nothing in it is the exception: it is passed over, changes no key and gives nothing to the caller

### Requirement: A handshake never delays the charger
While a handshake runs, the gap between two RAPI frames SHALL stay below 2000 ms, a user change to Off SHALL be stored within 2000 ms of its arrival (5000 ms during the download of an update), and the verification of the server SHALL keep core 0 for at most 1200 ms in one go. The other tasks SHALL run between two records received from the server. A handshake that has not finished 15 s after the TCP connection SHALL be ended. This SHALL hold with one core as with two.

#### Scenario: Off during a handshake
- **WHEN** no update runs and a user sets mode Off while Nova verifies a chain of P-384 certificates on a single-core board
- **THEN** the Off is stored within 2000 ms

#### Scenario: Silent server
- **WHEN** a server accepts the TCP connection and never answers
- **THEN** the connection ends with `timeout` within 15 s, and its memory is freed

#### Scenario: Network lost during the handshake
- **WHEN** the station loses its network while a handshake waits for the server
- **THEN** the connection ends within 15 s, and its memory is freed

### Requirement: A server cannot order long computations
Nova SHALL check at most 3 signatures of certificates per connection, and SHALL look at no more than the first 2 certificates sent after the server's own.

#### Scenario: Forged chain
- **WHEN** a server sends 4 false intermediates that all carry the name of the authority
- **THEN** the connection ends with `tls_certificate` after at most 3 signature checks

#### Scenario: Long private chain
- **WHEN** the path to the trusted authority goes through 3 other authorities
- **THEN** the connection ends with `tls_certificate`, without a signature check

### Requirement: The stack keeps its margin with TLS
The main stack used with a TLS handshake and two event streams SHALL be at most 24,576 B, whichever task opens the connection.

#### Scenario: Longest chain accepted
- **WHEN** Nova verifies a chain of three RSA certificates up to an RSA 4096 authority
- **THEN** the main stack used is at most 24,576 B

#### Scenario: Four false intermediates
- **WHEN** a server sends 4 false intermediates that all carry the name of the authority
- **THEN** the main stack used is at most 24,576 B

### Requirement: Nothing secret in the log
The log SHALL give the host, the step and the error of a failed connection, and never a key, a password or the data exchanged.

#### Scenario: Refused certificate
- **WHEN** a connection ends with `tls_certificate`
- **THEN** the log holds the host and the reason, such as expired or wrong name
