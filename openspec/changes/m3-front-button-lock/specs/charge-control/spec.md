## ADDED Requirements

### Requirement: The front button can be locked
While the front button is locked, a short press SHALL send no control frame and change neither a pause, a stop nor a mode, in every state; it SHALL emit a "button ignored: locked" event. Locking and unlocking SHALL change neither the charge in progress nor a pause already made. A button that Nova does not own SHALL be reported as such.

#### Scenario: Press while charging
- **WHEN** the button is locked, the controller charges and `$AN 0` arrives
- **THEN** no `$FS` is sent, the charge goes on and the event is emitted

#### Scenario: Press while paused
- **WHEN** the button is locked, the user paused the charge and `$AN 0` arrives
- **THEN** no `$FE` is sent and the pause stays

#### Scenario: Locked after a pause by the button
- **WHEN** the charge was paused by a press and the button is then locked
- **THEN** the pause stays and a resume from the web UI ends it

#### Scenario: Button not owned
- **WHEN** the controller refused to hand over its button, the lock is stored, and a local press makes it report state 0xFE
- **THEN** the stop is respected as an external stop
