## MODIFIED Requirements

### Requirement: Forbidden commands are not encodable by normal code
The normal command interface SHALL NOT be able to produce `$SC <n> M`, persistent `$SC <n>`, `$FF <D|F|G|R|T|V|O|Z|P|L> 0`, `$FF P 1`, `$Z0`, `$FF E <x>`, `$SK` without argument, or `$FC`. `$FF P 0` removes the PP cable-rating cap and `$FF L 0` removes the post-reboot boot lock, both persistently. LCD text SHALL NOT contain `$`, `^`, `*` or `:`.

#### Scenario: Write-once hardware max is blocked
- **WHEN** normal code requests a current-capacity command with the `M` flag
- **THEN** the request is rejected at compile time or returns a "forbidden command" error, and no frame is produced

#### Scenario: Safety check disable is blocked
- **WHEN** normal code requests `FF G 0`
- **THEN** no frame is produced and a "forbidden command" error is returned

#### Scenario: PP auto-ampacity disable is blocked
- **WHEN** normal code asks for `FF P 0` or `FF P 1`
- **THEN** no normal command represents it and no frame is produced: only an installer command does
