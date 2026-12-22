# firmware-update delta

## RENAMED Requirements

- FROM: `### Requirement: The restart after a Nova update leaves a hand-over note`
- TO: `### Requirement: A pause of Nova's own leaves a hand-over note`

- FROM: `### Requirement: The hand-over note names its switch`
- TO: `### Requirement: The hand-over note names the entry of the next boot`

- FROM: `### Requirement: The hand-over note needs every command in its snapshot`
- TO: `### Requirement: No hand-over note while a command is on its way`

## ADDED Requirements

### Requirement: No hand-over note for an unknown entry
There SHALL be no hand-over note when `otadata` cannot be read, when the bootloader accepts an entry of it but none selects the running slot, nor after a switch that took no hold. At every switch the note SHALL be cleared before `otadata` is written.

#### Scenario: New image rolled back
- **WHEN** a new image that booted from the sequence 7 crashes before its mark, and the bootloader boots the previous image from the sequence 6
- **THEN** a note that names 7 is not accepted, and the sleeping controller is "paused externally"

#### Scenario: Crash while the switch writes otadata
- **WHEN** the unit resets after a held update's switch began and before its `otadata` entry is complete, and the previous image boots from its own entry
- **THEN** no note that names the new entry is accepted

## MODIFIED Requirements

### Requirement: A pause of Nova's own leaves a hand-over note
While the charging core offers its pause for a hand-over (`charge-control`, "Only a confirmed gate pause may be handed over"), the control core SHALL keep the hand-over note set in RTC slow memory. It SHALL clear the note in the same step as the input that ends the offer, before it sends any frame or answers any command. Only the control core SHALL set the note; any other code SHALL only clear it. No restart, planned or not, SHALL need a write of its own, and the note SHALL cost no flash write.

#### Scenario: Update with the controller held by the update only
- **WHEN** a held Nova upload completes, the controller sleeps with a vehicle in state B only because of the update gate, and the unit restarts into the new image
- **THEN** the new image reports "paused by Nova", sends no `$FE` within 30000 ms of its start nor before every gate has stayed open for the resume dwell, then sends one `$FE`, and the vehicle charges

#### Scenario: Update with no vehicle
- **WHEN** a held Nova upload completes with the controller asleep in state A
- **THEN** the new image wakes the controller with one `$FE` after the minimum off time and the dwell, and the controller reports state 0x01

#### Scenario: User paused during the upload
- **WHEN** the user paused the charge during a held upload that then completes
- **THEN** there is no note, and the new image reports the sleeping controller as "paused externally" and sends no `$FE` until a resume

#### Scenario: Link down at the restart
- **WHEN** the link is down when the unit restarts after a switch
- **THEN** there is no note, and a sleeping controller is an external stop for the new image

#### Scenario: Installer restart after the switch
- **WHEN** an installer restart is requested after the switch of a held Nova upload and before the switch's own restart
- **THEN** that restart waits as an unattended restart, and the note follows the same rule as for the switch's own restart

#### Scenario: Crash during an upload
- **WHEN** the firmware panics during a held upload while the controller sleeps only because of the update gate, confirmed by a reading, and `otadata` is not yet written
- **THEN** the next boot finds a valid note, reports "paused by Nova", and sends one `$FE` after the minimum off time and the dwell

#### Scenario: Button not owned at the restart
- **WHEN** a held Nova upload completes while the controller sleeps for the update gate only, and the controller button is not owned by Nova
- **THEN** there is no note, and the new image reports the sleeping controller as "paused externally"

#### Scenario: Foreign-confirmed switch leaves no note
- **WHEN** an upload with `confirm=foreign-image` switches and the unit restarts
- **THEN** the note is cleared before `otadata` is written, and stays clear

#### Scenario: Installer restart during a load shedding stop
- **WHEN** an installer restarts the unit during a load shedding stop confirmed by the controller
- **THEN** the next boot logs a valid note, and the charge resumes without a user once shedding allows it

#### Scenario: Panic during a load shedding stop
- **WHEN** the firmware panics on either core during a load shedding stop confirmed by the controller
- **THEN** the next boot logs a valid note, and the charge resumes without a user once shedding allows it

#### Scenario: Control core hung during a load shedding stop
- **WHEN** the control core stops making progress during a load shedding stop and the watchdog resets the unit
- **THEN** the next boot logs a valid note

#### Scenario: User pause just before a crash
- **WHEN** a pause command is answered 200 during a load shedding stop and the firmware panics right after
- **THEN** the next boot finds no note and reports "paused externally"

### Requirement: The hand-over note needs a confirmed pause
The hand-over note SHALL be set only once a state reading of the sleeping controller, received after the controller accepted Nova's latest `$FS`, confirms Nova's pause.

#### Scenario: No note for an external stop after a refused resume
- **WHEN** the controller sleeps for an external stop, the controller refuses the user's resume (`$NK`), and a held Nova upload's `$FS` reaches the sleeping controller and the unit restarts before the next state reading
- **THEN** there is no note, and the new image reports the sleeping controller as "paused externally"

#### Scenario: Second crash before the taken-over pause is confirmed
- **WHEN** a boot took over a pause and the unit panics again before the controller accepted a `$FS` of that boot and a reading followed
- **THEN** the next boot finds no note and reports "paused externally"

### Requirement: The hand-over note names the entry of the next boot
The hand-over note SHALL be three words: a fixed magic, a number, and the complement of the magic XOR that number. The number SHALL be the sequence of the `otadata` entry the running image booted from or, once an update that held the charger switches, the sequence that switch writes. With no usable entry (no entry that the bootloader accepts, and none for the running slot) it SHALL be `0xFFFFFFFF`, which is never a sequence.

#### Scenario: Note written after a held update
- **WHEN** a held Nova upload's switch wrote the `otadata` sequence 7 and the pause is still offered
- **THEN** the note reads the magic, 7, and the complement of the magic XOR 7

#### Scenario: Note without a switch
- **WHEN** an image that booted from the `otadata` sequence 6 holds a confirmed gate pause
- **THEN** the note names 6

#### Scenario: Unit flashed over USB
- **WHEN** an image that booted with no usable `otadata` entry (blank after a USB flash, or torn) panics during a confirmed gate pause
- **THEN** the next boot, still with no usable entry, finds a valid note

### Requirement: No hand-over note while a command is on its way
The network core SHALL clear the hand-over note before it hands any command to the control core, and SHALL have a single way to do both. The control core SHALL set the note only when no command is queued and not yet applied, read in the same critical section as its write.

#### Scenario: Restart that gives up with a command not yet published
- **WHEN** a restart gives up at its bound while a pause command that the charging core applied is not yet in a published snapshot
- **THEN** there is no note

#### Scenario: Restart with a command still queued
- **WHEN** the unit restarts while a user command is queued and not yet applied
- **THEN** there is no note

#### Scenario: Control core hung with a command queued
- **WHEN** the control core hangs during a gate pause, a client then sends a pause command, and the watchdog resets the unit
- **THEN** the next boot finds no note and sends no `$FE` until a resume

### Requirement: Every boot reads and clears the hand-over note
At every boot the firmware SHALL read the hand-over note and the reset cause and clear the note right after the chip's initialisation, before any other step. A note SHALL be valid only if the last reset was a software reset or a reset by Nova's own watchdog, its magic and its check word match, and it names the entry this boot came from. A valid note SHALL be passed to the charging core as its start hint, before the RAPI link can send a frame.

#### Scenario: Power-on
- **WHEN** the unit is powered on
- **THEN** the note reads as zero and no hand-over applies

#### Scenario: Note used by one boot only
- **WHEN** a boot found a valid note and the unit resets again before the control core set a new one
- **THEN** the next boot finds no valid note

#### Scenario: Crash before the note is judged
- **WHEN** a boot finds a correct note and crashes before it knows which `otadata` entry it came from
- **THEN** the next boot finds no note, and a sleeping controller is "paused externally"

#### Scenario: Stale note after a downgrade
- **WHEN** a held Nova upload installs an older Nova image that neither reads nor clears the note, the user later pauses the charge, and an update back to a Nova image with the hand-over switches with no power cycle in between
- **THEN** the new image finds the note's sequence different from its own `otadata` entry, treats the sleeping controller as "paused externally", and sends no `$FE` until a resume

#### Scenario: Another reset cause
- **WHEN** the reset cause is neither a software reset nor Nova's own watchdog, and the words still hold a correct note
- **THEN** the note is not accepted, and a sleeping controller is "paused externally"
