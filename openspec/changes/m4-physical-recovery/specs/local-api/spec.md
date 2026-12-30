## MODIFIED Requirements

### Requirement: Restart and factory reset
With an installer session, Nova SHALL restart on POST /api/v1/installer/restart. A factory reset requested over HTTP SHALL need the confirmation "factory-reset" and the current PIN, SHALL pause charging and wait up to 10000 ms for the controller to stop or the link to be down before erasing, and SHALL answer 202 before erasing.

#### Scenario: Unconfirmed factory reset
- **WHEN** an installer session posts {"current_pin": "482916"} to /api/v1/installer/factory-reset
- **THEN** the response is 400 and nothing is erased

#### Scenario: Factory reset during a charge
- **WHEN** a confirmed factory reset with the correct PIN arrives while charging
- **THEN** `$FS` is sent, the erase starts only after the controller reports it stopped charging, and the response is 202

#### Scenario: Pause not confirmed
- **WHEN** the controller still reports charging 10000 ms after the reset's pause
- **THEN** the response is 503 "pause_not_confirmed" and nothing is erased
