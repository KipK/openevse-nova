## MODIFIED Requirements

### Requirement: The tries are not repeated for the same plug-in
After two tries, with their switch-off or without, Nova SHALL make no other until state 0x03 is read, the unplug is confirmed, or the user ends a pause or a reached limit, starts a Boost, shows a badge to start or gives the start of `manual-start`. A resume that does none of these SHALL NOT count. A single reading of 0x01 SHALL NOT count as an unplug. A vehicle that went from state 0x03 to 0x02 without a pause by Nova, outside a short charge, SHALL get none until state 0x03 or an unplug.

#### Scenario: Clouds after a failure
- **WHEN** both tries failed in mode Solar and the sun pauses and resumes the charge five times
- **THEN** no `$FD` is sent

#### Scenario: State 0x01 at each start
- **WHEN** a connected vehicle that never starts reads 0x01 once after every `$FE`, then 0x02
- **THEN** two `$FD` at most are sent

#### Scenario: Vehicle not seen while the controller sleeps
- **WHEN** the vehicle shows in state 0x02 but not in 0xFE, and never starts
- **THEN** the pauses of a try are two at most

#### Scenario: Asked by the user
- **WHEN** both tries failed, the user pauses, then resumes, and the state stays 0x02 for 60 s
- **THEN** a switch-off of 10 s follows

#### Scenario: Resume repeated
- **WHEN** an automation sends Resume every 30 s to a vehicle that never starts
- **THEN** two `$FD` at most are sent

#### Scenario: Manual start after the tries
- **WHEN** both tries failed in mode Scheduled, Off then Normal is chosen, the vehicle waits for its start, and Resume or a short press gives it
- **THEN** two tries are possible again, and a later Resume that starts nothing adds none

#### Scenario: Charged, then paused again
- **WHEN** a try succeeds, the slot ends, and the next slot finds the vehicle asleep again
- **THEN** two tries are possible again

#### Scenario: Full vehicle
- **WHEN** the vehicle ends its charge itself, the slot ends, and `$FE` at the next slot leaves state 0x02
- **THEN** no `$FD` is sent
