# Spec Delta

## MODIFIED Requirements

### Requirement: The meter is saved every 5 minutes while it changes
While its values changed since the last save, Nova SHALL save the meter 300 s after the last save attempt, at a session close, on a reset or an import, and once before a restart Nova initiates, after every user write. That last save SHALL NOT start during a factory reset, with read-only storage or with less than 5000 ms of the restart's limit left. A meter save SHALL be the lowest-priority configuration write and SHALL never delay a stored Off beyond the bounds of the `config` capability.

#### Scenario: Long charge
- **WHEN** a charge runs for 3600 s with the vehicle plugged before and after it
- **THEN** 11 to 13 periodic saves happen during it, besides any session close

#### Scenario: Power cut
- **WHEN** power is lost during a charge
- **THEN** after the restart the total energy is at least the value of the last save, at most 300 s of charging older than the cut

#### Scenario: Idle charger
- **WHEN** for 24 h no vehicle charges, whether one is plugged in or not, and no session opens or closes
- **THEN** no meter save happens

#### Scenario: Installer restart during a charge
- **WHEN** an installer restarts Nova 200 s after the last save during a charge, with no user write pending
- **THEN** one meter save is attempted before the restart, within the restart's bound

#### Scenario: Restart with slow storage
- **WHEN** an installer restarts Nova during a charge, with no user write pending, after a store that took 3300 ms
- **THEN** one meter save is attempted before the restart

#### Scenario: Restart with little time left for the meter
- **WHEN** a restart was asked and less than 5000 ms of its limit are left once the user writes are stored
- **THEN** no meter save is started for the restart, and the energy since the last save is lost

#### Scenario: Factory reset during a charge
- **WHEN** a factory reset runs while the meter has unsaved values
- **THEN** no meter save happens from the reset's start until the restart, and the energy record stays erased

#### Scenario: Off during a meter save
- **WHEN** mode Off is set while a meter save is in flight
- **THEN** the Off is stored within the bounds the `config` capability gives for an Off, and is written before any queued meter save
