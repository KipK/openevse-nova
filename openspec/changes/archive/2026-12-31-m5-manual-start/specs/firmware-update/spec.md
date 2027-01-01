## MODIFIED Requirements

### Requirement: Every boot reads and clears the hand-over note
At every boot the firmware SHALL read the hand-over note and the reset cause and clear the note right after the chip's initialisation, before any other step. A note SHALL be valid only if the reset cause is 3 (software) or 7 (watchdog), its magic and its check word match, and it names the entry this boot came from. A valid note SHALL be passed to the charging core as its start hint, before the RAPI link can send a frame.

#### Scenario: Power-on
- **WHEN** the unit is powered on
- **THEN** the note reads as zero and no hand-over by the note applies; for a started charge see `manual-start`, "A dip that restarts only Nova does not hold a started charge"

#### Scenario: Note used by one boot only
- **WHEN** a boot found a valid note and the unit resets again before a new one was set
- **THEN** the next boot finds no valid note

#### Scenario: Crash before the note is judged
- **WHEN** a boot finds a correct note and crashes before it knows which `otadata` entry it came from
- **THEN** the next boot finds no note, and a sleeping controller is "paused by Nova (user pause)"

#### Scenario: Stale note after a downgrade
- **WHEN** a held Nova upload installs an older Nova image that neither reads nor clears the note, the user later pauses the charge, and an update back to a Nova image with the hand-over switches with no power cycle in between
- **THEN** the new image finds the note's sequence different from its own `otadata` entry, treats the sleeping controller as "paused by Nova (user pause)", and sends no `$FE` until a resume

#### Scenario: Another reset cause
- **WHEN** the reset cause is neither 3 nor 7, and the words still hold a correct note
- **THEN** the note is not accepted, and a sleeping controller is "paused by Nova (user pause)", except for a started charge after cause 1 or 15 (`manual-start`)
