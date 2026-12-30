## ADDED Requirements

### Requirement: A transfer with the reader is not cut
A requested restart of Nova, and each flash write or erase and each step of PIN hashing made while it runs, SHALL wait for the end of the transfer under way with the badge reader; no transfer SHALL start before the reset or the end of that operation. Each wait SHALL last at most 250 ms, then the restart or the operation goes on. No Off SHALL be lost because of this wait.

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

### Requirement: A transfer cut by a reset is ended first
At each start, before its first transfer with a real reader, Nova SHALL bring the byte under way to its end without a START or a STOP in the middle of it, whatever the bit at which the last run was cut, unless Nova itself was holding the data line low then.

#### Scenario: Reset in the middle of a reply
- **WHEN** Nova starts while the reader is in the middle of a byte it sends or receives
- **THEN** the reader ends its transfer and acknowledges the next one

### Requirement: A failed reader leaves the state of its bus in the log
When Nova logs that a real reader failed, it SHALL also log the level of both lines of the bus.

#### Scenario: Reader that blocks its bus
- **WHEN** the reader keeps a line low and is reported failed
- **THEN** the log says which line is low

### Requirement: The bus of the reader is used sparingly
With a real reader, Nova SHALL start a look for a badge at most every 500 ms, and a look that finds the reader ready SHALL take at most 6 transfers.

#### Scenario: Look for a badge
- **WHEN** a reader that is set up answers within 30 ms
- **THEN** one look takes 6 transfers, with or without a badge

## MODIFIED Requirements

### Requirement: A held badge counts once
A held badge SHALL count once and SHALL be removed before a new presentation, also after boot or recovery. A badge SHALL count as removed after at least 4 polls in a row without one, spanning at least 1400 ms. A failed poll SHALL restart that count, and another badge seen before its end SHALL have no effect.

#### Scenario: Reader returns
- **WHEN** a reader returns with a known badge still on it and no permission was given
- **THEN** the failure clears but the gate stays closed until the badge is removed and presented again

#### Scenario: Missed reads
- **WHEN** a held badge starts a charge, then two polls out of three miss it for a minute
- **THEN** the charge goes on

#### Scenario: Repeated polls
- **WHEN** a badge stays in the field through ten polls
- **THEN** only the first presentation has an effect and the 60 s deadline never moves
