## ADDED Requirements

### Requirement: An Off while an encrypted connection opens
While Nova verifies the server of an encrypted connection, a user change to Off SHALL be applied and stored within 2000 ms. This bound replaces the 1000 ms of "Settings survive a restart" and, during a download, of the `firmware-update` requirement "An Off during an update is stored within the configuration bound", for that time only.

#### Scenario: Off at the worst moment
- **WHEN** the user sets mode Off just as Nova starts to verify a server with P-384 certificates
- **THEN** Off is stored within 2000 ms, and a power cut after that restarts Nova in mode Off
