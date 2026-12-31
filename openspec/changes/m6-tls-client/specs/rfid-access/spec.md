## MODIFIED Requirements

### Requirement: A transfer with the reader is not cut
A requested restart of Nova, and each flash write or erase, each step of PIN hashing and each computation of the opening of an encrypted connection made while it runs, SHALL wait for the end of the transfer under way with the badge reader; no transfer SHALL start before the reset or the end of that operation. Each wait SHALL last at most 250 ms, then the restart or the operation goes on. No Off SHALL be lost because of this wait.

#### Scenario: Restart with a working reader
- **WHEN** Nova is restarted, or updated, while it polls the reader
- **THEN** the reader answers after the restart, without a power cut

#### Scenario: Restart with a reader stuck in a transfer
- **WHEN** a transfer never ends and a restart is requested
- **THEN** Nova restarts, 250 ms later at most because of the reader

#### Scenario: Login with a reader stuck in a transfer
- **WHEN** a transfer never ends and the installer logs in
- **THEN** the login is accepted

#### Scenario: Stored Off with a reader stuck in a transfer
- **WHEN** a transfer never ends, mode Off is set and Nova restarts
- **THEN** Nova is still in mode Off after the restart

#### Scenario: Encrypted connections with a working reader
- **WHEN** Nova opens 50 encrypted connections in a row while it polls the reader
- **THEN** the reader still reads a badge, without a power cut

#### Scenario: Encrypted connection with a reader stuck in a transfer
- **WHEN** a transfer never ends and an encrypted connection is opened to a valid server
- **THEN** the connection opens
