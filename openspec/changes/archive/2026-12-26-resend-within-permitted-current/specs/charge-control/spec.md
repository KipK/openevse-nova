## MODIFIED Requirements

### Requirement: Never above the permitted current
Every run target SHALL be the resolver's controller target for the latest inputs. Nova SHALL NOT ask the controller for a current above the permitted current, including across resyncs, controller reboots and commands. The one exception is `$SC 6 V`, the lowest value, when a pause follows or is in force.

#### Scenario: Cable cap below the user limit
- **WHEN** the user limit is 32000 mA and the cable cap 20000 mA
- **THEN** every `$SC n V` sent has n ≤ 20

#### Scenario: Load shedding cap falls in the turn of a controller reboot
- **WHEN** Nova charges at 32 A, and the load shedding cap falls to 20 A in the turn that learns of a controller reboot
- **THEN** no `$SC n V` sent from that turn on has n > 20 while the cap lasts
