## ADDED Requirements

### Requirement: An Off while an encrypted connection opens
While Nova verifies the server of an encrypted connection, a user change to Off SHALL be applied and stored within 2000 ms of its arrival at the charger. This bound replaces the 1000 ms of "Settings survive a restart", for that time only. During the download of an update the bound SHALL be 5000 ms, that of a held update (`firmware-update`, "An Off during an update is stored within the configuration bound").

#### Scenario: Off at the worst moment
- **WHEN** no update runs and the user sets mode Off just as Nova starts to verify a server with P-384 certificates
- **THEN** Off is stored within 2000 ms, and a power cut after that restarts Nova in mode Off
