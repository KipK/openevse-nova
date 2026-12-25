## MODIFIED Requirements

### Requirement: A sleep reported while the link is down is external
From the moment the link goes down until it is synced again or a controller reboot is handled, an `$AT FE` SHALL latch an external stop, and a pending resume SHALL have no effect. Exception (design D5): when Nova's `$FS` was still unsettled at the drop (pending, or unconfirmed with no state other than 0xFE read since), that `$AT` is Nova's, unless it shows the boot-lock flag 0x4000 again after the lock was seen released.

#### Scenario: Sleep reported while the link is down
- **WHEN** the controller was stopped locally, a resume is accepted while the line is cut, the link goes down, the controller reboots unseen into its boot lock, a press sleeps it and its `$AT FE` reaches Nova while the link is down, then the controller reboots unseen again into 0x00
- **THEN** an external stop is latched and the resume has no effect: after the resync no `$SB` and no `$FE` are sent until a new resume decision; without that `$AT FE` the outcome is the same, because the gate the cut closed cancelled the resume before its lost `$FE` got an answer (requirement "A resume cancelled without a final answer keeps the external stop")

#### Scenario: Own pause reported while the link is down
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line and the link goes down, then the controller's `$AT FE` arrives while the link is still down
- **THEN** the sleep is attributed to Nova: after the resync the status is "paused by Nova (mode Off)" and setting mode Normal sends `$FE`

#### Scenario: Own pause lost, then a reboot into the boot lock
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line, the controller sleeps by itself, reboots unseen into its boot lock, and a press sleeps it with an `$AT FE` showing the flag 0x4000 while the link is down
- **THEN** the sleep is external: no `$SB` and no `$FE` are sent until a resume decision

#### Scenario: Local stop during the resync after a cut
- **WHEN** Nova holds the controller paused for a closed gate, the link goes down, a local wake is lost on the cut line, the probe is answered, and the controller is stopped locally before the resync ends, its `$AT FE` received
- **THEN** an external stop is latched: once the gate is open no `$FE` is sent until a resume decision, and the status is "paused externally"

#### Scenario: Reboot handled during the resync after a cut
- **WHEN** mode Off holds the controller paused, the link goes down, and `$AT 00` then `$AB` arrive during the resync that follows, so that Nova's `$FS` is sent again and answered by `$OK` and an `$AT FE`
- **THEN** the pause is Nova's: the status is "paused by Nova (mode Off)"

#### Scenario: Own pause reported during the resync after a cut
- **WHEN** Nova's `$FS` for mode Off is lost on a cut line, the link goes down, the probe is answered, and the controller's `$AT FE` arrives before the resync ends
- **THEN** the sleep is attributed to Nova, as while the link is down

#### Scenario: Link flap over a pause of Nova
- **WHEN** Nova holds the controller paused for a closed gate, the link goes down and the resync ends with a `$GS` in state 0xFE, no `$AT` received
- **THEN** the pause stays Nova's, and `$FE` is sent once the gate is open and the dwell is over
