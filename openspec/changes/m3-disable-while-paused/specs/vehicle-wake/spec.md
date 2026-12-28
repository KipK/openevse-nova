## Purpose

Defines the optional short switch-off of the charger that wakes a sleeping vehicle just before Nova starts its charge again.

## ADDED Requirements

### Requirement: The wake option is off by default
The option SHALL be an optional entry of the system record, off by default and with an unreadable record, kept across restarts and cleared by a factory reset. A change SHALL apply without a restart. While it is off, Nova SHALL send no `$FD` of its own.

#### Scenario: Option off
- **WHEN** the option is off and Nova resumes any pause
- **THEN** no `$FD` is sent

#### Scenario: Record of an earlier image
- **WHEN** Nova starts with a system record written before this option existed
- **THEN** the option is off and the other settings are as stored

### Requirement: The charger is switched off for 5 s before a restart
With the option on, before the `$FE` of a resume Nova SHALL send `$GS`, and `$FD` as the next frame only if the answer shows state 0xFE, a vehicle connected, the relay open and no boot lock. Otherwise `$FE` SHALL follow without `$FD`. After `$FD`, `$FE` SHALL be sent no earlier than 5000 ms later, by every rule of a resume. There SHALL be one `$FD` at most per resume decision.

#### Scenario: Resume by the user
- **WHEN** the option is on, a vehicle stayed connected during a pause of more than 30000 ms, and the user resumes
- **THEN** `$FD` is sent, and at least 5000 ms later `$SC`, then `$FE`

#### Scenario: Start of a slot
- **WHEN** the option is on, a vehicle has waited for hours in mode Scheduled, and its slot starts
- **THEN** the same frames are sent, once

#### Scenario: No vehicle
- **WHEN** Nova resumes and `$GS` shows no vehicle
- **THEN** `$FE` is sent and no `$FD`

#### Scenario: Relay still closed
- **WHEN** `$GS` shows state 0xFE with the relay flag 0x0040
- **THEN** no `$FD` is sent

#### Scenario: Vehicle that does not start
- **WHEN** the vehicle draws nothing after `$FE`
- **THEN** no other `$FD` is sent until a new pause and a new resume

### Requirement: A failed switch-off does not hold the charge
A `$FD` that is refused, or that gets no answer and leaves the controller in state 0xFE, SHALL be followed by `$FE` as without the option.

#### Scenario: Refused
- **WHEN** `$FD` is answered `$NK` with its sequence id
- **THEN** `$SC`, then `$FE` are sent, and the charge starts

#### Scenario: Reply lost
- **WHEN** `$FD` gets no answer and the next reading shows state 0xFF
- **THEN** no other `$FD` is sent, and `$FE` is sent once 5000 ms have passed

### Requirement: A pause during the switch-off is an ordinary pause
While the controller is disabled by Nova and the target is no longer a resume, Nova SHALL send `$FS` and no `$FE`.

#### Scenario: User pause
- **WHEN** the user pauses 2000 ms after `$FD`
- **THEN** `$FS` is sent, the controller sleeps, no `$FE` is sent, and the status is a user pause

#### Scenario: Gate closed after the resume of an external stop
- **WHEN** the user resumed an external stop and the fault reading goes stale 2000 ms after `$FD`
- **THEN** `$FS` is sent, and the status is "paused externally" once the reading is back

#### Scenario: Update started
- **WHEN** a firmware update takes its hold 2000 ms after `$FD`
- **THEN** `$FS` is sent, and the update goes on only as with any other pause

### Requirement: A controller found disabled at the start of Nova is put to sleep
With the option on, when the first state read after a start of Nova is 0xFF, Nova SHALL latch an external stop and send `$FS`. It SHALL send no `$FE` before a resume decision. With the option off, or in state 0xFF from any other cause, the rules for a disabled controller SHALL apply.

#### Scenario: Crash during the switch-off
- **WHEN** Nova restarts 2000 ms after its `$FD`, with a hand-over note or not
- **THEN** `$FS` is sent, the status is "paused externally", and a resume by the user starts the charge

#### Scenario: Slot after the crash
- **WHEN** in the same case a slot starts and the user has done nothing
- **THEN** no `$FE` is sent

#### Scenario: Disabled from the console
- **WHEN** the option is on and an installer sends `$FD` from the debug console
- **THEN** the status is "disabled" and Nova sends neither `$FS` nor `$FE`

### Requirement: The session goes on during the switch-off
From its `$FD` to the next state other than 0xFF, Nova SHALL report the pause as resuming and the presence of the vehicle as unknown. The session, its limit and a Boost SHALL go on.

#### Scenario: Session kept
- **WHEN** a session of 5000 Wh with a limit of 10000 Wh is resumed with the option on
- **THEN** the session goes on from 5000 Wh and the limit is still in force

#### Scenario: Unplugged during the switch-off
- **WHEN** the vehicle is unplugged 2000 ms after `$FD`
- **THEN** the session closes after two readings without a vehicle that follow the wake
