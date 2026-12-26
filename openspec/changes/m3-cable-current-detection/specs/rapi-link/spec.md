## ADDED Requirements

### Requirement: One path carries installer commands
The link SHALL send an installer command only when it is submitted with an unexpired installer grant, while synced, with a state "no vehicle" read at most 5000 ms before, and with no other installer command in progress. It SHALL check these conditions when it sends the frame, send the frame at most once, and then run a resync. The commands allowed SHALL be only `$FF P 0` and `$FF P 1`.

#### Scenario: Accepted
- **WHEN** `$FF P 1` is submitted with a live grant on a synced link without a vehicle
- **THEN** it is sent once, and a resync follows

#### Scenario: Grant expired while waiting
- **WHEN** the grant expires before the frame can be sent
- **THEN** the frame is never sent and the command ends as refused

#### Scenario: Controller reboot while waiting
- **WHEN** the controller reboots after the command was submitted and before it was sent
- **THEN** the frame is never sent and the command ends as refused

#### Scenario: Random operation sequences
- **WHEN** random byte streams, ticks, targets, controller boots and installer commands are applied
- **THEN** each accepted command gives at most one frame, never with a vehicle connected, and every other link invariant holds

## MODIFIED Requirements

### Requirement: Installer-only commands are not reachable through the link
Except as "One path carries installer commands" says, the link SHALL offer no operation that emits persistent `$SC <n>`, `$SC <n> M`, `$FF <safety> 0`, `$FF P 0`, `$Z0`, `$FF E` or `$FC`, even if the codec is built with installer-only commands.

#### Scenario: Codec built with installer commands
- **WHEN** the codec is compiled with installer commands and any sequence of link operations without an installer command is performed
- **THEN** no emitted frame body starts with `SC` and ends with `M`, and no `SC <n>` frame without `V` is emitted
