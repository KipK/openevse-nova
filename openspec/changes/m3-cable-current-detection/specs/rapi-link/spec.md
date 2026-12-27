## ADDED Requirements

### Requirement: One path carries installer commands
The link SHALL hold at most one installer command, submitted with an unexpired installer grant. It SHALL send it only while synced, within 3000 ms of the request, after every safety command and any feature request in progress, and at most once.

#### Scenario: Accepted
- **WHEN** `$FF P 1` is submitted with a live grant on a synced link without a vehicle
- **THEN** a `$GS` is sent, then `$FF P 1` once, and a resync follows

#### Scenario: Grant expired while waiting
- **WHEN** the grant expires before the frame can be sent
- **THEN** the frame is never sent and the command ends as refused

#### Scenario: Controller reboot while waiting
- **WHEN** the controller reboots after the command was submitted and before it was sent
- **THEN** the frame is never sent and the command ends as refused

#### Scenario: Button request in progress
- **WHEN** an installer command is submitted while `$FF B 0` waits for its answer
- **THEN** it is sent only after the button request ended

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets, controller boots and installer commands are applied
- **THEN** each accepted command gives at most one frame, never on a reading that shows a vehicle, and every other link invariant holds

### Requirement: An installer command leaves right after a new state reading
The link SHALL send a `$GS` for the installer command, and the command SHALL be the frame right after its answer. If another frame goes first, `$GS` SHALL be sent again. The command SHALL leave only if this answer, and any `$AT` since, shows state 0x01 or 0xFE without the vehicle flag and with the boot lock released, or a case where the setting itself can block the controller.

#### Scenario: Controller start before the write
- **WHEN** `$FF P 0` waits, the last reading allows it, and an `$AT` with state 0x00 arrives
- **THEN** it is a controller start: the command is dropped and nothing is written

#### Scenario: Safety command in between
- **WHEN** a lower current must be sent after the answer to the `$GS` and before `$FF P 1`
- **THEN** the current is sent, then a new `$GS`, then `$FF P 1`

#### Scenario: Plugged in after the reading
- **WHEN** an `$AT` with the vehicle flag arrives after the answer to the `$GS` and before `$FF P 1` is sent
- **THEN** `$FF P 1` is never sent and the command ends as refused

#### Scenario: Boot lock shown
- **WHEN** the answer to the `$GS` is state 0xFE with the boot lock and without the vehicle flag
- **THEN** `$FF P 1` is never sent, and `$FF P 0` would be

### Requirement: Commands of the installer path
The installer path SHALL carry only `$FF P 0` and `$FF P 1`. Any other installer command SHALL be refused when it is submitted, and nothing SHALL be sent for it.

#### Scenario: Command not carried
- **WHEN** the heartbeat acknowledgement is submitted with a live grant
- **THEN** it is refused and `$SY 165` is never sent

### Requirement: The resync after an installer command is not a link cut
As soon as an installer command ends, answered, refused or timed out, the link SHALL resync, with no poll in between. It SHALL report neither a link cut nor a controller reboot for it, and SHALL still take a boot lock shown again, or a boot report, as a controller reboot.

#### Scenario: Reply lost
- **WHEN** `$FF P 1` gets no answer within the reply timeout
- **THEN** the next frame is `$GV`

#### Scenario: Vehicle plugged in while asleep
- **WHEN** Nova pauses the charger and `$AT FE` with the vehicle flag arrives during this resync
- **THEN** no stop at the charger is recorded, and the charge starts when Nova ends its pause

#### Scenario: Controller restart during the write
- **WHEN** the boot lock was released, the controller restarts unseen during the write, and the `$GS` of the resync shows the boot lock again
- **THEN** a controller reboot is reported and handled

### Requirement: The resync after an installer command keeps the state of the charge
During this resync the heartbeat SHALL stay as verified before until `$GY` is answered, so that no gate closes. A wake of the controller first read after it SHALL NOT end a pause asked by the user. A feature, energy or console request in progress SHALL end as on a link loss. After it, the current and the run state of the target SHALL be applied again.

#### Scenario: Resume just before
- **WHEN** the user resumes after a stop at the charger and an installer command goes before `$FE`
- **THEN** `$FE` is sent after the resync and the stop is not recorded again

#### Scenario: Pause asked by the user
- **WHEN** the user has paused the charge and the first state read in the resync is 0x01
- **THEN** the pause stays and `$FS` is sent after the resync

#### Scenario: Restart that is not seen
- **WHEN** a controller with its boot lock off restarts during the write, with a target of 10 A
- **THEN** `$SC 10 V` is sent after the resync, whatever current was applied before

## MODIFIED Requirements

### Requirement: EEPROM-writing commands are read-verified, never retried blindly
For a feature request of the core, Nova SHALL send `$FF <letter> <0|1>` only after a fresh `$GE` shows the feature in the other state. After a failed attempt, it SHALL re-read `$GE` and re-send only if the flag still differs, at most 3 attempts in total. An installer command SHALL follow "One path carries installer commands" instead and is never re-sent.

#### Scenario: Feature already in the requested state
- **WHEN** the core asks to disable the front button and `$GE` shows the button-disabled bit set
- **THEN** no `$FF` frame is emitted and the request completes as "already set"

#### Scenario: Feature write timed out but was applied
- **WHEN** `$FF B 0` times out and the following `$GE` shows the bit now set
- **THEN** `$FF` is not re-sent and the request completes as applied

#### Scenario: Link down rejects a feature request
- **WHEN** the link is down and the core requests a feature change
- **THEN** the request is rejected with reason "controller link down" and no frame is emitted

### Requirement: Installer-only commands are not reachable through the link
Except as "One path carries installer commands" says, the link SHALL offer no operation that emits persistent `$SC <n>`, `$SC <n> M`, `$FF <safety> 0`, `$FF P <0|1>`, `$Z0`, `$FF E` or `$FC`, even if the codec is built with installer-only commands.

#### Scenario: Codec built with installer commands
- **WHEN** the codec is compiled with installer commands and any sequence of link operations without an installer command is performed
- **THEN** no emitted frame body starts with `SC` and ends with `M`, and no `SC <n>` frame without `V` is emitted
