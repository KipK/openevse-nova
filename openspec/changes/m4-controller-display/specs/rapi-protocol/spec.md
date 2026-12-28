## ADDED Requirements

### Requirement: Display commands
Nova SHALL be able to encode who writes the display (`$F0 0` for Nova, `$F0 1` for the controller), a text at a column and a line (`$FP`), and a backlight colour from 0 to 7 (`$FB`). A text SHALL be 1 to 16 printable ASCII characters with at most 5 spaces, in any place: the controller puts each space back, and refuses a frame of more than 10 words. The debug console SHALL keep its own rule: single spaces and no colon.

#### Scenario: Blanks
- **WHEN** Nova encodes a text of 5 spaces at column 11 of line 0
- **THEN** the frame body is `FP 11 0 ` followed by 5 spaces, and the frame has 10 words

#### Scenario: Sixth space
- **WHEN** Nova encodes a text with 6 spaces
- **THEN** encoding fails and no bytes are produced

#### Scenario: Time of day
- **WHEN** Nova encodes the text `Starts 22:00`
- **THEN** the text is in the frame as it is, before Nova's sequence number

#### Scenario: Console unchanged
- **WHEN** an installer sends `$FP 0 0 a  b` or `$FP 0 0 22:00` on the console
- **THEN** it is refused with reason `invalid`

## MODIFIED Requirements

### Requirement: Forbidden commands are not encodable by normal code
The normal command interface SHALL NOT be able to produce `$SC <n> M`, persistent `$SC <n>`, `$FF <D|F|G|R|T|V|O|Z|P|L> 0`, `$FF P 1`, `$Z0`, `$FF E <x>`, `$SK` without argument, or `$FC`. `$FF P 0` removes the PP cable-rating cap and `$FF L 0` removes the post-reboot boot lock, both persistently. LCD text SHALL NOT contain `$`, `^` or `*`.

#### Scenario: Write-once hardware max is blocked
- **WHEN** normal code requests a current-capacity command with the `M` flag
- **THEN** the request is rejected at compile time or returns a "forbidden command" error, and no frame is produced

#### Scenario: Safety check disable is blocked
- **WHEN** normal code requests `FF G 0`
- **THEN** no frame is produced and a "forbidden command" error is returned

#### Scenario: PP auto-ampacity disable is blocked
- **WHEN** normal code asks for `FF P 0` or `FF P 1`
- **THEN** no normal command represents it and no frame is produced: only an installer command does
