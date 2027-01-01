# Spec Delta

## ADDED Requirements

### Requirement: The overrun signal is on only after a live message
The overrun signal SHALL be on from one live message that says on until a live message that says off, a payload error or null, a meter settings revision change, a restart, or 900 s without another live message that says on. A retained message SHALL never change it. The refresh delay SHALL NOT apply to it. The loss of the broker SHALL NOT change it.

#### Scenario: Source that dies with the signal on
- **WHEN** a live `ON` is received and nothing arrives after it
- **THEN** the signal is on for 900 s after its receipt, then off

#### Scenario: Source that sends with each meter message
- **WHEN** a live `ON` is received every 30 s for one hour
- **THEN** the signal stays on for the whole hour

#### Scenario: Source unavailable
- **WHEN** the signal is on and `unavailable` arrives on its topic, or null over HTTP
- **THEN** the signal is off within 1000 ms and no fallback applies

#### Scenario: Restart of Nova
- **WHEN** the signal is on and Nova restarts
- **THEN** the signal is off until the next live message that says on

#### Scenario: Off missed during a broker restart
- **WHEN** the signal is on, the broker restarts, and the message that says off is sent while Nova is disconnected
- **THEN** the signal goes off at the next live message that says off, and at the latest 900 s after the last one that said on
