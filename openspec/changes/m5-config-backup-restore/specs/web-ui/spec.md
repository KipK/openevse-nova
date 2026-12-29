# web-ui Delta Specification

## ADDED Requirements

### Requirement: Review and restore a file from Access
Access SHALL offer a JSON download and local file selection in French and English. Before any upload the page SHALL show all target settings, highlight load shedding and inputs even if unchanged, name settings kept on the charger, explain that the charger will restart in Off, and require explicit confirmation. The UI SHALL treat file text as untrusted, persist no copy itself and discard the draft on cancellation, lock or exit.

#### Scenario: Confirm a change of source
- **WHEN** the installer selects a file switching grid power to HTTP and disabling shedding
- **THEN** both changes are highlighted, the need to check the target automation and token is explained, and nothing is sent until confirmation

#### Scenario: Another installer changes a setting during review
- **WHEN** the file disables shedding, shedding was off at download and another installer has since enabled it
- **THEN** the confirmation still explicitly shows that the file will disable shedding and replace the saved settings

#### Scenario: Cancel or lock
- **WHEN** the installer cancels, locks Access or leaves during review
- **THEN** no PUT is sent and no file remains selected

### Requirement: Explain an uncertain restore
The UI SHALL show refusal reasons, distinguish a lost reply from success, avoid automatic retry, and on reconnect require a new comparison with the saved settings or explain how to recover from an incomplete restore. It SHALL NOT change mode or send a start command.

#### Scenario: Reply lost at restart
- **WHEN** the PUT connection drops before a success response
- **THEN** the UI reports an unknown outcome and offers to check saved settings after login without resending the file

#### Scenario: Incomplete after a cut
- **WHEN** the installer opens Access after an interrupted restore
- **THEN** the page explains why charging is inhibited and offers a complete retry or the normal factory reset with its loss warning
