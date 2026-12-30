# rapi-protocol Specification

## Purpose

Defines how Nova encodes commands to, and decodes frames from, the OpenEVSE controller over RAPI, so that every higher layer works with validated, typed messages and never emits malformed or unsafe commands.

## Requirements

### Requirement: Command frame encoding
Nova SHALL encode every command as `$` + command + space-separated arguments + ` :SS` + `^XK` + CR. SS is the two-digit uppercase hex sequence id, in the range 01–FF. XK is the two-digit uppercase hex XOR of every byte before `^`.

#### Scenario: Encode a command with arguments
- **WHEN** Nova encodes command `SC` with arguments `16 V` and sequence id 0x2A
- **THEN** the frame is `$SC 16 V :2A^` followed by the XOR checksum of `$SC 16 V :2A` and a single CR byte

#### Scenario: Sequence id zero is never used
- **WHEN** the sequence counter wraps past 0xFF
- **THEN** the next sequence id is 0x01, not 0x00

### Requirement: Frame length limit
Nova SHALL refuse to encode any frame whose length from `$` to the checksum, CR excluded, exceeds 31 bytes. It SHALL also refuse frames with more than 10 tokens. The AVR controller (`ESRAPI_BUFLEN` 32) silently drops over-long frames without replying, and answers a bare `$NK` (no sequence id) to frames with more than 10 tokens.

#### Scenario: Over-long LCD text is rejected
- **WHEN** Nova encodes an `FP` command whose frame would be 32 bytes long
- **THEN** encoding fails with a "frame too long" error and no bytes are produced

#### Scenario: Too many tokens is rejected
- **WHEN** Nova encodes a command that would have 11 tokens
- **THEN** encoding fails and no bytes are produced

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

### Requirement: Heartbeat commands
Nova SHALL be able to encode the heartbeat configuration `$SY <interval> 6`, the bare pulse `$SY` and the acknowledgement `$SY 165`. The fallback current SHALL always be 6 A, and the interval SHALL be 1 to 60 s. The controller only lowers current when the fallback is below the present current, and its interval timer overflows above 65 s on AVR.

#### Scenario: Heartbeat configuration
- **WHEN** Nova encodes a heartbeat configuration with a 30 s interval
- **THEN** the frame body is `SY 30 6`

#### Scenario: Out-of-range heartbeat interval
- **WHEN** Nova encodes a heartbeat configuration with a 0 s or 61 s interval
- **THEN** encoding fails and no bytes are produced

#### Scenario: Heartbeat pulse
- **WHEN** Nova encodes a heartbeat pulse
- **THEN** the frame body is `SY`

### Requirement: Line reception
Nova SHALL treat CR as the only line terminator and ignore LF bytes. It SHALL discard bytes received before a `$` and restart the line on any `$`. It SHALL drop lines longer than its bounded buffer without failing.

#### Scenario: Boot junk is ignored
- **WHEN** the controller emits `0\r\n` followed by `$AB 00 9.0.0.core^XX\r`
- **THEN** exactly one frame `$AB 00 9.0.0.core` is delivered and the junk produces no frame and no error event

#### Scenario: Restart on a new dollar sign
- **WHEN** the bytes `$OK 12$AT 03 03 16 0100^XX\r` are received
- **THEN** only the `$AT …` frame is delivered

### Requirement: Checksum validation
Nova SHALL accept a received frame only if its `^XK` checksum matches, comparing hex digits case-insensitively. A frame with a wrong checksum SHALL be reported as corrupt and not decoded. A frame without a checksum SHALL be reported as unchecked and not decoded.

#### Scenario: Corrupted response
- **WHEN** a frame `$OK 9.0.0.core 6.0.0 :05^00` with a wrong checksum is received
- **THEN** it is reported as corrupt and is not matched to any pending command

### Requirement: Response correlation by sequence id
Nova SHALL match an `$OK`/`$NK` response to the pending command by its sequence id. A response carrying a different sequence id SHALL be discarded as stale. A `$NK` without a sequence id SHALL be treated as a rejection of the pending command (the controller's answer to a corrupted command).

#### Scenario: Matching response
- **WHEN** command `:2A` is pending and `$OK 1 :2A^XX` is received
- **THEN** the pending command completes with data `1`

#### Scenario: Stale response
- **WHEN** command `:2B` is pending and `$OK :2A^XX` is received
- **THEN** the frame is discarded and the command `:2B` remains pending

#### Scenario: Controller could not read our command
- **WHEN** a command is pending and `$NK^XX` without a sequence id is received
- **THEN** the pending command completes as rejected with reason "controller reported checksum error"

### Requirement: Asynchronous notifications
Nova SHALL decode `$AT`, `$AB`, `$AN` and `$WF` as typed events, whether or not a command is pending. They SHALL NOT complete the pending command.

#### Scenario: State change arrives before the response
- **WHEN** command `:10` is pending and `$AT 03 03 16 0140^XX` arrives before `$OK :10^XX`
- **THEN** a state event is emitted: state 0x03, pilot 0x03, capacity 16 A, vflags 0x0140
- **AND** the command `:10` completes only when `$OK :10` arrives

#### Scenario: Controller reboot
- **WHEN** `$AB 00 8.2.3.T2^XX` is received
- **THEN** a controller-boot event is emitted with postcode 0x00 and version `8.2.3.T2`

### Requirement: Typed responses for used commands
Nova SHALL decode the replies of `GV`, `GS`, `GG`, `GU`, `GC`, `GE`, `GF`, `GP`, `SC`, `SB` and `SY` into typed values. Hex fields (state, pilot, vflags, flags, fault counters) and decimal fields SHALL be parsed in their actual base. Units SHALL be integers: mA, mV, Ws/Wh, s, 0.1 °C. Extra trailing fields after the known ones SHALL be ignored (forward compatibility with newer firmware and the simulator); missing or malformed known fields SHALL fail.

#### Scenario: Status reply
- **WHEN** the reply to `GS` is `$OK 03 1234 03 0140`
- **THEN** it decodes to state 0x03, elapsed 1234 s, pilot 0x03, vflags 0x0140

#### Scenario: Clamped current is reported
- **WHEN** the reply to `SC 40 V` is `$NK 32`
- **THEN** it decodes as "clamped", with the applied current 32 A

#### Scenario: Boot lock release refused
- **WHEN** the reply to `SB` is `$OK 1`
- **THEN** it decodes as "refused" (controller in fault), not as success

#### Scenario: Extra trailing fields are ignored
- **WHEN** the reply to `GG` is `$OK 0 240000 1 0` (OpenEVSE_Emulator adds two fields; the controller sends two)
- **THEN** it decodes to 0 mA and 240000 mV

#### Scenario: Absent temperature sensor
- **WHEN** a `GP` reply contains `-2560` for a sensor
- **THEN** that sensor decodes as absent, not as −256.0 °C

### Requirement: Controller variant detection
Nova SHALL derive the controller generation and build variant from the `GV` reply: three numbers separated by dots, then a suffix `.T2`, `.core`, `.legacy`, `.SAMD`, `.noWIFI`, `.EU` or none. Any other text after the three numbers SHALL be an unrecognised suffix, which keeps them. One leading `D` (development build) SHALL be ignored for this from generation 9 on, and kept in the version shown. Any other string SHALL decode as "unknown variant", without failing.

#### Scenario: EmonEVSE v8
- **WHEN** the reply to `GV` is `$OK 8.2.3.T2 5.2.1`
- **THEN** the variant is generation 8, suffix `.T2`

#### Scenario: UK/EU build v8
- **WHEN** the reply to `GV` is `$OK 8.2.3.EU 5.2.1`
- **THEN** the variant is generation 8, suffix `.EU`, tested, and its `$GE` flags are read as v8.2's

#### Scenario: Unrecognised suffix keeps the generation
- **WHEN** the reply to `GV` is `$OK 9.0.0.weird 5.2.1`
- **THEN** the variant is generation 9, minor 0, patch 0, with an unrecognised suffix, tested

#### Scenario: Unknown version string
- **WHEN** the reply to `GV` is `$OK 7.1.3 5.0.1`
- **THEN** the variant is generation 7, no suffix, flagged as untested

#### Scenario: Development build
- **WHEN** the reply to `GV` is `$OK D9.0.0.legacy 6.0.0`
- **THEN** the variant is generation 9, minor 0, patch 0, suffix `.legacy`, tested, and the version shown is `D9.0.0.legacy`

#### Scenario: Development build of generation 8
- **WHEN** the reply to `GV` is `$OK D8.5.0 5.2.1` and `$GE` reports bit 0x2000
- **THEN** it decodes as "unknown variant", the flags are read with the v9 table, and the disabled boot lock is reported

#### Scenario: Other prefix
- **WHEN** the reply to `GV` is `$OK X9.0.0 6.0.0`
- **THEN** it decodes as "unknown variant", without failing

#### Scenario: Other text after the numbers
- **WHEN** the reply to `GV` is `$OK 9.4.3.core.lcd 6.0.0` or `$OK 9.4.3-rc1 6.0.0`
- **THEN** the variant is generation 9, minor 4, patch 3, with an unrecognised suffix, tested

### Requirement: Robust decoding
Decoding SHALL never panic and SHALL use bounded memory for any input byte sequence. Malformed frames SHALL produce a decode error.

#### Scenario: Random bytes
- **WHEN** an arbitrary sequence of up to 4096 random bytes is fed to the decoder
- **THEN** decoding terminates without panic and memory use stays within the configured buffer size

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
