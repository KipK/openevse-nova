## ADDED Requirements

### Requirement: A transfer with the reader is not cut
A requested restart of Nova, and each flash write or erase and each step of PIN hashing made while it runs, SHALL wait for the end of the transfer under way with the badge reader; no transfer SHALL start before the reset or the end of that operation. Each wait SHALL last at most 200 ms, then the restart or the operation goes on. No Off SHALL be lost because of this wait.

#### Scenario: Restart with a working reader
- **WHEN** Nova is restarted, or updated, while it polls the reader
- **THEN** the reader answers after the restart, without a power cut

#### Scenario: Restart with a reader stuck in a transfer
- **WHEN** a transfer never ends and a restart is requested
- **THEN** Nova restarts, 200 ms later at most because of the reader

#### Scenario: Login with a reader stuck in a transfer
- **WHEN** a transfer never ends and the installer logs in
- **THEN** the login is accepted

#### Scenario: Stored Off with a reader stuck in a transfer
- **WHEN** a transfer never ends, mode Off is set and Nova restarts
- **THEN** Nova is still in mode Off after the restart

### Requirement: A transfer cut by a reset is ended first
At each start, before its first transfer with a real reader, Nova SHALL bring the byte under way to its end without a START or a STOP in the middle of it, whatever the bit at which the last run was cut.

#### Scenario: Reset in the middle of a reply
- **WHEN** Nova starts while the reader is in the middle of a byte it sends or receives
- **THEN** the reader ends its transfer and acknowledges the next one

### Requirement: A failed reader leaves the state of its bus in the log
When Nova logs that a real reader failed, it SHALL also log the level of both lines of the bus.

#### Scenario: Reader that blocks its bus
- **WHEN** the reader keeps a line low and is reported failed
- **THEN** the log says which line is low
