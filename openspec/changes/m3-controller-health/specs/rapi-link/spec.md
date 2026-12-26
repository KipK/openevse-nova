## MODIFIED Requirements

### Requirement: Polling schedule
While synced, Nova SHALL poll `$GG` every 1000 ms, `$GS` every 5000 ms, `$GP` every 30000 ms, and `$GC` every 5000 ms in states 0x02/0x03 and every 30000 ms otherwise, plus on every state change between unplugged and plugged. It SHALL poll `$GF` after every resync, on every entry into a fault state and every 300000 ms, and `$GP` at once when `$GC` first reads a current below the target. Polls SHALL yield to every other command.

#### Scenario: Vehicle plugged in
- **WHEN** an `$AT` reports a change from state 0x01 to 0x02
- **THEN** `$GC` is sent before the next scheduled `$GC` poll

#### Scenario: Fault counted
- **WHEN** the controller enters fault state 0x07
- **THEN** `$GF` is sent before its next 300000 ms poll

#### Scenario: Fault counters refused
- **WHEN** `$GF` is answered `$NK`
- **THEN** the link stays up and synced, and `$GF` is asked again only at its next poll

### Requirement: Disabled safety checks are reported
After every resync Nova SHALL report, as a prominent warning, each controller safety check that `$GE` shows as disabled (diode, vent, ground, stuck relay, temperature, and on v9 over-current and boot lock). The GFI self-test SHALL NOT give a warning. Nova SHALL NOT change them automatically.

#### Scenario: Ground check disabled on the controller
- **WHEN** `$GE` reports the ground-check-disabled bit 0x0008 during resync
- **THEN** a "safety check disabled: ground" warning is reported and no `$FF` frame is emitted

#### Scenario: Boot lock disabled on a v9 controller
- **WHEN** `$GE` on a v9 controller reports bit 0x2000
- **THEN** a "safety check disabled: boot lock" warning is reported and charging is not blocked

#### Scenario: GFI self-test disabled on the controller
- **WHEN** `$GE` reports the GFI-test-disabled bit 0x0200 and no other disabled check
- **THEN** no warning is reported and no `$FF` frame is emitted
