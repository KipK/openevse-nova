## ADDED Requirements

### Requirement: The MQTT page offers an encrypted connection
The MQTT page SHALL offer the encrypted connection as a switch. Turning it on SHALL change the port to 8883 if it reads 1883, and turning it off SHALL do the reverse. When the change needs the MQTT password again, because the switch goes off or the port changes, the page SHALL ask for it before it saves.

#### Scenario: Turned on
- **WHEN** the port reads 1883 and the installer turns the switch on
- **THEN** the port reads 8883 and nothing is sent before the installer saves

#### Scenario: Port of the user
- **WHEN** the port reads 9001 and the installer turns the switch on
- **THEN** the port still reads 9001

#### Scenario: Turned off with a password stored
- **WHEN** a password is stored and the installer turns the switch off
- **THEN** the page asks for the password before it saves

### Requirement: The MQTT page takes the broker's certificate from a file
While the switch is on, the page SHALL say whether a certificate is stored, and SHALL offer an installer session to choose a PEM or DER file or to remove the certificate. It SHALL refuse, before it sends anything, a file that holds a private key and a PEM file without exactly one certificate. Nova checks the rest, and the page SHALL say when it refuses the file.

#### Scenario: PEM file
- **WHEN** the installer chooses a PEM file with one certificate
- **THEN** it is sent as DER, and the page says that a certificate is stored

#### Scenario: Private key chosen by mistake
- **WHEN** the file holds a private key, in PEM or in DER
- **THEN** the page refuses it, says that this file must stay secret, and sends nothing

### Requirement: Encryption errors are told in plain words
For `tls_certificate` the status SHALL say that the broker's certificate is refused and name what to check: the certificate given to Nova and the name of the broker. For `tls_handshake` it SHALL say that the encrypted connection did not open, without giving one cause as certain. For `clock_not_set` it SHALL say that the charger does not have the time yet.

#### Scenario: Refused certificate
- **WHEN** the last error is `tls_certificate`
- **THEN** the page says that the broker's certificate is refused, and to check the certificate and the broker's name

#### Scenario: Chain too long
- **WHEN** the broker offers TLS 1.3 but sends more certificates than Nova can receive
- **THEN** the page does not say that the broker lacks TLS 1.3
