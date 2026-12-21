## ADDED Requirements

### Requirement: A resume cancelled without a final answer keeps the external stop
A resume decision that ended an external stop and is cancelled (closing gate, mode Off, pause) before its `$FE` got a final answer (`$OK` or `$NK`) SHALL leave the external stop latched, whether or not that `$FE` was sent. A later active state reading SHALL still end it.

#### Scenario: Resume cancelled after its `$FE` got no answer
- **WHEN** the controller went to sleep by itself, the user sends resume with every gate open, the `$FE` is sent and gets no reply (timeout) or a bare `$NK`, and a gate closes before `$FE` is sent again, then Nova's `$FS` is accepted with the controller still in state 0xFE
- **THEN** the status is "paused externally" at the latest from the next state reading (0xFE), and once the gate reopens no `$FE` is sent, even after the resume dwell, until a new resume decision

#### Scenario: Lost `$FE` that did wake the controller
- **WHEN** the user resumed an external stop, the controller woke on the `$FE` but its reply was lost, and a gate closes before Nova reads the new state
- **THEN** the next state reading (0x03) ends the external stop, and Nova's `$FS` for the gate is Nova's pause, resumed after the dwell once the gate reopens

## MODIFIED Requirements

### Requirement: A sleep reported while the link is down is external
An `$AT FE` received while the link is down SHALL latch an external stop, and a pending resume SHALL have no effect, whether or not a reboot is detected. Exception (design D5): when Nova's `$FS` was still unsettled at the drop (pending, or unconfirmed with no state read since), that `$AT` is Nova's, unless it shows the boot-lock flag 0x4000 again after the lock was seen released.

#### Scenario: Sleep reported while the link is down
- **WHEN** the controller was stopped locally, a resume is accepted while the line is cut, the link goes down, the controller reboots unseen into its boot lock, a press sleeps it and its `$AT FE` reaches Nova while the link is down, then the controller reboots unseen again into 0x00
- **THEN** an external stop is latched and the resume has no effect: after the resync no `$SB` and no `$FE` are sent until a new resume decision; without that `$AT FE` the outcome is the same, because the gate the cut closed cancelled the resume before its lost `$FE` got an answer (requirement "A resume cancelled without a final answer keeps the external stop")

#### Scenario: Own pause reported while the link is down
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line and the link goes down, then the controller's `$AT FE` arrives while the link is still down
- **THEN** the sleep is attributed to Nova: after the resync the status is "paused by Nova (mode Off)" and setting mode Normal sends `$FE`

#### Scenario: Own pause lost, then a reboot into the boot lock
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line, the controller sleeps by itself, reboots unseen into its boot lock, and a press sleeps it with an `$AT FE` showing the flag 0x4000 while the link is down
- **THEN** the sleep is external: no `$SB` and no `$FE` are sent until a resume decision
