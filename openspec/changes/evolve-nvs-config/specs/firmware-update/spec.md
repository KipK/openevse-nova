# Spec Delta

## ADDED Requirements

### Requirement: The initial storage transition is offline
The first extensible installation SHALL pair a compatible firmware with fresh or host-restored storage. A trial over pre-transition Nova records SHALL NOT convert, erase or modify them or confirm the image. Recovery across the boundary SHALL use matching firmware and data.

#### Scenario: Unsupported trial
- **WHEN** a trial boots over a map containing pre-transition records
- **THEN** the map remains untouched, charging is inhibited and the trial stays unconfirmed

## MODIFIED Requirements

### Requirement: An unconfirmed image writes no new record format
Until confirmation Nova SHALL use only record kinds and majors supported by the rollback image. Unsupported writes SHALL wait unless already subject to refusal. Supported writes SHALL retain unknown optional entries. Off SHALL never wait for confirmation on compatible storage.

#### Scenario: Change during the first 30 s
- **WHEN** the current limit is reduced 5 s after a compatible trial boot
- **THEN** the rollback image reads the reduced limit after a successful save

#### Scenario: Absent record of a new kind before the mark
- **WHEN** a trial would introduce an unsupported kind
- **THEN** rollback finds no such item

#### Scenario: Compatible trial rewrite
- **WHEN** a trial saves Off alongside a schedule, session limit and unknown option
- **THEN** rollback reads Off, the schedule, limit and unchanged option

#### Scenario: MQTT before confirmation
- **WHEN** a trial receives an MQTT settings change
- **THEN** the change is refused without a queued write and rollback finds the original MQTT record

#### Scenario: Older format before the mark
- **WHEN** a trial finds a pre-transition envelope before confirmation
- **THEN** the trial refuses to write or confirm and leaves recovery to the matching prior image
