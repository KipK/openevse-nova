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
While the switch is on, the page SHALL say whether a certificate is stored, and SHALL offer an installer session to choose a PEM or DER file or to remove the certificate. It SHALL refuse, before it sends anything, a file without a certificate, with several certificates, or that holds a private key.

#### Scenario: PEM file
- **WHEN** the installer chooses a PEM file with one certificate
- **THEN** the certificate is stored and the page shows its fingerprint

#### Scenario: Private key chosen by mistake
- **WHEN** the file holds a private key
- **THEN** the page refuses it, says that this file must stay secret, and sends nothing

### Requirement: Encryption errors are told in plain words
The connection status SHALL say in plain words that the broker's certificate is refused, that the broker offers no compatible encryption, or that the charger does not have the time yet.

#### Scenario: Refused certificate
- **WHEN** the last error is `tls_certificate`
- **THEN** the page says that the broker's certificate is refused and points to the certificate setting
