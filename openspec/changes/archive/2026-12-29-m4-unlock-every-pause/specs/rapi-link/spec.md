## MODIFIED Requirements

### Requirement: Turning the boot lock off is not a reboot
While the boot lock is shown, `$FF L 0` SHALL be sent only if the state read for it is 0xFE without the vehicle flag. With the delay timer flag 0x1000, it SHALL NOT be sent. The link SHALL NOT take the change, or the lock still shown after it, for a controller reboot, and SHALL send `$SB` and `$FE` only by their usual rules.

#### Scenario: Turned off while asleep
- **WHEN** Nova is in Off and `$FF L 0` is answered in state 0xFE with the boot lock shown
- **THEN** no reboot is reported, no `$FE` is sent, `$SB` follows only by its usual rules, and the controller stays asleep

#### Scenario: Waiting awake
- **WHEN** `$FF L 0` is submitted with a live grant and the state read is 0x00 with the boot lock shown
- **THEN** `$FF L 0` is never sent

#### Scenario: Woken by the delay timer
- **WHEN** `$FF L 0` is submitted with a live grant and the state read is 0xFE with the boot lock and the flag 0x1000
- **THEN** `$FF L 0` is never sent
