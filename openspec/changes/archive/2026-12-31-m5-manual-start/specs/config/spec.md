## ADDED Requirements

### Requirement: Settings that may be optional entries
Only these five settings close to a permission SHALL be entries: the list of open pages, whose loss closes all but Schedule; a comfort limit on a session, with whether it was reached; the random start window, whose loss starts a charge at the planned time; the manual start option, whose loss gives back the automatic start; the start given to a car, whose loss makes it wait.

#### Scenario: Start dropped by an older image
- **WHEN** an older image writes the user record during a started charge, and the new image is installed again
- **THEN** with the option on, the car waits for a new start

### Requirement: The manual start option is kept
The option of `manual-start` SHALL be an optional entry of the system record, off by default and with an unreadable record, kept across restarts and cleared by a factory reset.

#### Scenario: Record of an earlier image
- **WHEN** Nova starts with a system record written before this option existed
- **THEN** the option is off, the other settings are as stored, and nothing is written at start

### Requirement: The start of a charge is stored at once
Whether a car seen connected was started SHALL be an optional entry of the user record, "no" when absent. A change of it SHALL be stored at once, without the delay of a limit or the minimum time between changes of mode, and a planned restart SHALL wait for that write as for a change of mode. It SHALL never delay or prevent a change to mode Off. Nova SHALL write nothing for it while it does not change.

#### Scenario: Power cut after a start
- **WHEN** a start is accepted for a car seen connected and the power is cut 2000 ms later, with storage working
- **THEN** the stored record says that the car was started

#### Scenario: Restart right after a start
- **WHEN** a start is accepted with the minimum off time passed, and a planned restart follows 100 ms later
- **THEN** the restart waits for the write, and the charge goes on after it

#### Scenario: Start right after a change of mode
- **WHEN** mode Normal was stored 2000 ms ago and a start is accepted
- **THEN** the start is stored within 1000 ms, with storage working

#### Scenario: No car seen yet
- **WHEN** a start is accepted while the presence is unknown
- **THEN** nothing is written for it before a car is seen

#### Scenario: Write failure
- **WHEN** the write of a start fails
- **THEN** the charge goes on, the warning "settings not saved" is exposed, and the write is tried again at least every 1000 ms

#### Scenario: Off right after a start
- **WHEN** mode Off follows a start by 100 ms, with at least the 24 hot read cache lines available to storage
- **THEN** mode Off is stored within 1000 ms

#### Scenario: Unreadable user record
- **WHEN** the user record is unreadable at start
- **THEN** Nova is in mode Off and no start is in force

## MODIFIED Requirements

### Requirement: Safety settings are never optional entries
An optional entry SHALL never carry, lower, or change the meaning of: Off, the installer maximum, the phase count, a load shedding limit, fallback or input (topic, unit, sign), a permission gate, or access. Exceptions: "Settings that may be optional entries". An image SHALL find a record of a format version above its own unreadable.

#### Scenario: Installer record of a newer format
- **WHEN** an image reads an installer record of a format version above its own
- **THEN** the gate "installer configuration invalid" is closed, no charge starts, and a warning is exposed
