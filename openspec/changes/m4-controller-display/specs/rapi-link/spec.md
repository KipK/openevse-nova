## ADDED Requirements

### Requirement: Display commands never delay anything else
The link SHALL send `$F0`, `$FP` and `$FB` only while synced and when no other command or poll is due, one at a time, at most 4 per second. It SHALL never retry one, and an unanswered or refused one SHALL NOT count toward link down. Text not yet sent SHALL be replaced by newer text, never queued.

#### Scenario: Pause during a redraw
- **WHEN** a pause is decided while both lines wait to be written
- **THEN** `$FS` is the next frame

#### Scenario: Display command without an answer
- **WHEN** a `$FP` gets no answer
- **THEN** the link stays up, and the text comes again with the next change or refresh

#### Scenario: Controller without a display
- **WHEN** `$FP` is refused 3 times in a row
- **THEN** no display command is sent until the next sync, and charging is not affected

#### Scenario: Control delays with the display on
- **WHEN** random inputs are applied with a display that changes all the time
- **THEN** every deadline of the link requirements still holds
