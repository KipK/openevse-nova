## ADDED Requirements

### Requirement: A resume cancelled without a final answer keeps the external stop
A resume decision that ended an external stop and is cancelled (closing gate, mode Off, pause) before its `$FE` got a final answer (`$OK` or `$NK`) SHALL leave the external stop latched, whether or not that `$FE` was sent. A later active state reading SHALL still end it.

#### Scenario: Resume cancelled after its `$FE` got no answer
- **WHEN** the controller went to sleep by itself, the user sends resume with every gate open, the `$FE` is sent and gets no reply (timeout) or a bare `$NK`, and a gate closes before `$FE` is sent again, then Nova's `$FS` is accepted with the controller still in state 0xFE
- **THEN** the status is "paused externally" at the latest from the next state reading (0xFE), and once the gate reopens no `$FE` is sent, even after the resume dwell, until a new resume decision

#### Scenario: Lost `$FE` that did wake the controller
- **WHEN** the user resumed an external stop, the controller woke on the `$FE` but its reply was lost, and a gate closes before Nova reads the new state
- **THEN** the next state reading (0x03) ends the external stop, and Nova's `$FS` for the gate is Nova's pause, resumed after the dwell once the gate reopens
