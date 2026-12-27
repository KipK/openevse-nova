## MODIFIED Requirements

### Requirement: The schedule is stored with the user settings
Whether the schedule is on, its slots, the sun option, the goal, the time zone and the random start window SHALL be part of the user record. A change SHALL apply at once and be stored within 30000 ms, latest value first. It SHALL never delay or prevent a change to mode Off. An unreadable user record SHALL yield no schedule, no time zone, and mode Off.

#### Scenario: Schedule stored
- **WHEN** a schedule is saved and Nova restarts 31000 ms later
- **THEN** its slots, options, time zone and random start window are unchanged

#### Scenario: Schedule saved every second
- **WHEN** a client saves a different schedule every 1000 ms for 600000 ms
- **THEN** at most 21 user record writes happen, and the last holds the latest value

#### Scenario: Mode Scheduled right after the schedule
- **WHEN** a client turns the schedule on, sets mode Scheduled 100 ms later, and power is lost 1500 ms after that
- **THEN** Nova starts with both, never in mode Scheduled without its slots

#### Scenario: Off right after a schedule
- **WHEN** a schedule is saved and mode Off follows 100 ms later, with at least the 24 hot read cache lines available to storage
- **THEN** mode Off is stored within 1000 ms, with the schedule in the same record

#### Scenario: Damaged slot
- **WHEN** the stored record holds a slot or a time zone that the API would refuse
- **THEN** the record is unreadable and Nova starts by the rules of "Unreadable or missing records fail safe"

#### Scenario: Schedule stored by an earlier image
- **WHEN** Nova starts with a user record written before the random start window existed
- **THEN** the schedule is as stored and the window is 0

#### Scenario: Older image after a rollback
- **WHEN** a window of 30 min is stored and an image that does not know it runs
- **THEN** the schedule applies as stored and each charge starts at the planned time of its slot

### Requirement: Safety settings are never optional entries
An optional entry SHALL never carry, lower, or change the meaning of: Off, the installer maximum, the phase count, a load shedding limit, fallback or input (topic, unit, sign), a permission gate, or access. Three MAY be entries: the list of open pages, whose loss closes all but Schedule; a comfort limit on a session, with whether it was reached; the random start window, whose loss starts a charge at the planned time. An image SHALL find a record of a format version above its own unreadable.

#### Scenario: Installer record of a newer format
- **WHEN** an image reads an installer record of a format version above its own
- **THEN** the gate "installer configuration invalid" is closed, no charge starts, and a warning is exposed
