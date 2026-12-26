## Purpose

Defines the optional pause in which Nova switches the charger off for the vehicle once the relay is open, how it wakes it again, and what Nova knows and reports meanwhile.

## ADDED Requirements

### Requirement: The option is off by default
The option SHALL be an installer setting, off by default, kept across restarts and cleared by a factory reset. While it is off, Nova SHALL never disable the controller. Turning it off during such a pause SHALL bring the controller back to an ordinary pause.

#### Scenario: Option off
- **WHEN** the option is off and any pause takes place
- **THEN** no `$FD` is sent

#### Scenario: Turned off during a pause
- **WHEN** the controller is disabled by Nova for a user pause and the installer turns the option off
- **THEN** the controller ends asleep, the pause stays and the relay does not close

### Requirement: The controller is disabled only on an open relay
With the option on, Nova SHALL send `$FD` only while its target is a pause, after its own `$FS` was accepted and a later `$GS` showed state 0xFE with the relay open and a vehicle connected. It SHALL NOT send it during an external stop, a fault, a resync or a pending resume.

#### Scenario: Pause during a charge
- **WHEN** the user pauses a charge
- **THEN** `$FS` is sent, the relay is read open, and only then `$FD` is sent

#### Scenario: Relay still closed
- **WHEN** the controller sleeps and its relay is still read as closed
- **THEN** no `$FD` is sent

#### Scenario: No vehicle
- **WHEN** Nova pauses without a vehicle connected
- **THEN** the controller stays asleep, and a plug-in is seen as today

#### Scenario: Stopped at the charger
- **WHEN** the controller was stopped locally
- **THEN** no `$FD` is sent

### Requirement: A resume wakes a controller that Nova disabled
Nova SHALL treat state 0xFF as its own pause only if a `$FD` that it sent in this controller boot was accepted or is unconfirmed. It SHALL then resume with `$FE` by the same rules, delays and gates as from an ordinary pause. In any other case, state 0xFF SHALL be reported as disabled and Nova SHALL send no `$FE` by itself.

#### Scenario: Resume by the user
- **WHEN** the controller was disabled by Nova more than 30000 ms ago and the user resumes with every gate open
- **THEN** `$SC` is sent, then `$FE`, and the charge starts

#### Scenario: Disabled by something else
- **WHEN** the controller reports state 0xFF without a `$FD` from Nova
- **THEN** the status is "disabled" and no `$FE` is sent when a gate opens

#### Scenario: Controller reboot
- **WHEN** the controller restarts while disabled by Nova
- **THEN** the pause is applied again from the start: `$FS`, relay open, `$FD`

### Requirement: A disabled controller can always be woken by the user
With the option on, a resume by the user, a Boost or a change from Off to Normal SHALL be accepted on a controller found in state 0xFF whose origin Nova does not know, a restart of Nova included, and SHALL send `$FE`. An automatic decision SHALL NOT.

#### Scenario: Nova restarted during the pause
- **WHEN** Nova restarts without a hand-over note while the controller is disabled, and the user then resumes
- **THEN** `$FE` is sent and the charge starts

#### Scenario: Slot starts after the restart
- **WHEN** in the same case a slot starts and the user has done nothing
- **THEN** no `$FE` is sent, and the status says that a resume is needed

### Requirement: Presence is unknown while disabled
While the controller is disabled, Nova SHALL report the vehicle presence as unknown, SHALL keep the session open with its energy and time, and SHALL count no reading as an unplug. After the wake, the usual rules SHALL decide from fresh readings.

#### Scenario: Unplugged while disabled
- **WHEN** the vehicle leaves while the controller is disabled and the charge is then resumed
- **THEN** the session closes after two readings without a vehicle

#### Scenario: Still there
- **WHEN** the vehicle stayed connected
- **THEN** the session goes on with the same energy and the same limits
