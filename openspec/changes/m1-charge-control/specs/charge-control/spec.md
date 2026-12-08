# Spec Delta

## Purpose

Defines how Nova turns controller observations, user commands and the constraint resolver into the run/pause and current it asks the controller for, which state it reports, and which events it emits for the API and for settings persistence.

## ADDED Requirements

### Requirement: Charge status comes from fresh observations
Nova SHALL report a charge status (unknown, disconnected, connected, charging, paused by Nova, paused externally, fault) derived from the latest controller observations. Before the first completed resync, while the link is down, or when the state reading is older than its maximum age, the status SHALL be unknown. Each measured value SHALL carry its observation time and a stale flag.

#### Scenario: Nova restart while charging
- **WHEN** Nova starts while the controller charges in state 0x03
- **THEN** the status is "unknown" until the resync completes, then "charging", and no `$FS` is sent

#### Scenario: Link down hides the status
- **WHEN** the link goes down at t = 100000 ms while charging at 15800 mA measured
- **THEN** the status is "unknown" and the measured current is reported as 15800 mA observed at most at t = 100000 ms, marked stale

#### Scenario: Requested, effective and measured current
- **WHEN** the user limit is 16000 mA, the cable cap 20000 mA, the installer maximum 32000 mA, and `$GG` reports 15800 mA
- **THEN** the state reports user limit 16000 mA, permitted current 16000 mA with binding source "user", requested run at 16 A, and measured current 15800 mA

### Requirement: Target follows every input
Nova SHALL recompute the controller target from the resolver after every controller input, command and clock tick, and at least once per 1000 ms without input, tagged with the current sync generation. The link SHALL act only on the target computed from its latest snapshot.

#### Scenario: Target refreshed without input
- **WHEN** the link is synced, charging at 16 A, and no byte or command arrives for 30000 ms
- **THEN** a target of the current generation is set at least once per 1000 ms and heartbeat pulses continue

#### Scenario: Fault clears without a pause
- **WHEN** the controller reported GFCI fault state 0x06, the target was pause, and an `$AT` reports state 0x03 with the fault gone
- **THEN** the next control frame is not `$FS`, and the target is run at the permitted current

### Requirement: Never above the permitted current
Every run target SHALL be the resolver's controller target for the latest inputs. Nova SHALL NOT ask the controller for a current above the permitted current, including across resyncs, controller reboots and commands.

#### Scenario: Cable cap below the user limit
- **WHEN** the user limit is 32000 mA and the cable cap 20000 mA
- **THEN** every `$SC n V` sent has n ≤ 20

### Requirement: Commands are validated synchronously
Each command SHALL be accepted or refused in the call that submits it. A refused command SHALL change nothing and SHALL give a reason. An accepted command SHALL take effect in the same call. Commands SHALL be idempotent: repeating an accepted command SHALL change nothing more and emit no further event.

#### Scenario: Limit below the J1772 minimum
- **WHEN** the user sets a permanent limit of 5000 mA with an installer maximum of 32000 mA
- **THEN** the command is refused with reason "out of range 6000 to 32000 mA" and the limit is unchanged

#### Scenario: Limit above the installer maximum
- **WHEN** the user sets a permanent limit of 40000 mA with an installer maximum of 32000 mA
- **THEN** the command is refused with reason "out of range 6000 to 32000 mA"

#### Scenario: Repeated mode command
- **WHEN** mode Off is set twice in a row
- **THEN** both are accepted and exactly one settings event is emitted

### Requirement: Mode Off pauses within one loop period
In mode Off the controller target SHALL be pause from the call that accepts the command. While the link is synced, `$FS` SHALL be the next control frame and SHALL be sent within the reply timeout of 2000 ms. A controller that becomes active while the mode is Off SHALL be paused again.

#### Scenario: Off during charge
- **WHEN** the controller charges at 16 A, a `$GG` poll is in flight, and mode Off is accepted at t = 100000 ms
- **THEN** `$FS` is the next control frame, sent by t = 102000 ms, and no `$FE` is sent while the mode is Off

#### Scenario: Off while the link is down
- **WHEN** mode Off is accepted while the link is down
- **THEN** the command is accepted, the status stays "unknown", and after the next resync `$FS` is sent with no `$FE` before it

#### Scenario: Local resume while Off
- **WHEN** the mode is Off, the controller sleeps, and a local button press makes it report state 0x03
- **THEN** `$FS` is sent again within 1000 ms

### Requirement: Nova resumes only what it paused
Nova SHALL send `$FE` only when the controller was paused by Nova's own `$FS`, no external stop is latched, the mode is Normal and every gate is open. The resume SHALL be immediate when it follows a user command, otherwise only after every gate has stayed open for the resume dwell (default 60000 ms). Pausing SHALL never wait for a dwell.

#### Scenario: Resume after Off
- **WHEN** Nova paused the controller for mode Off and the user sets mode Normal with every gate open
- **THEN** `$FE` is sent without waiting for the dwell

#### Scenario: Automatic resume waits for the dwell
- **WHEN** Nova paused the controller at t = 0 because the fault reading went stale, and the reading is fresh and clear again at t = 5000 ms
- **THEN** no `$FE` is sent before t = 65000 ms, and `$FE` is sent after it if every gate stayed open

#### Scenario: Flapping gate
- **WHEN** the fault reading goes stale then fresh 5 times within 60000 ms
- **THEN** at most one `$FS` and no `$FE` are sent in that window

### Requirement: External stops are respected
When the controller is observed sleeping (0xFE) or disabled (0xFF) while Nova did not pause it (controller button, controller timer, or found so at Nova start), Nova SHALL report "paused externally" and SHALL NOT resume it until the user sets mode Normal. An external stop SHALL end when the controller is observed active again.

#### Scenario: Local stop during charge
- **WHEN** the controller charges at 16 A in mode Normal and reports state 0xFE after a local button press
- **THEN** the status is "paused externally", no `$FE` is sent, and later user limit changes still send `$SC n V`

#### Scenario: Sleeping controller at Nova start
- **WHEN** Nova starts in mode Normal and the resync finds the controller in state 0xFE
- **THEN** the status is "paused externally" and no `$FE` is sent

#### Scenario: Local stop survives a link flap
- **WHEN** the controller was stopped locally, then the link goes down and recovers with a new sync generation
- **THEN** no `$FE` is sent after the resync

#### Scenario: Gate blip does not undo a local stop
- **WHEN** the controller was stopped locally, then the state reading goes stale (fault gate closed) and is fresh again 5000 ms later
- **THEN** no `$FE` is sent, even after the resume dwell

#### Scenario: Local resume ends the stop
- **WHEN** the controller was stopped locally and reports state 0x03 after a second button press
- **THEN** the status is "charging" and a later local stop is again respected

#### Scenario: User resumes an external stop
- **WHEN** the controller was stopped locally and the user sets mode Normal with every gate open
- **THEN** `$FE` is sent and the status becomes "charging" once the controller reports state 0x03

### Requirement: User limit, permanent or temporary
The user SHALL set a permanent limit, or a temporary limit for 60 to 86400 s, each between 6000 mA and the installer maximum, and SHALL be able to clear the temporary limit. A decrease SHALL be the next control command sent. An increase SHALL pass through every cap.

#### Scenario: User lowers the limit during charge
- **WHEN** the controller charges at 32 A and the user sets a permanent limit of 10000 mA at t = 50000 ms
- **THEN** `$SC 10 V` is the next control frame, sent by t = 52000 ms

#### Scenario: Raise passes through the caps
- **WHEN** the cable cap is 20000 mA, the user limit 10000 mA, and the user sets a permanent limit of 32000 mA
- **THEN** `$SC 20 V` is sent and the binding source is "cable"

#### Scenario: Temporary limit ends
- **WHEN** the permanent limit is 32000 mA and a temporary limit of 10000 mA for 7200 s is set at t = 0
- **THEN** the target is 10 A until t = 7200000 ms, then 32 A, and a settings event without temporary limit is emitted

#### Scenario: Clear the temporary limit
- **WHEN** a temporary limit of 10000 mA is active over a permanent limit of 16000 mA and the user clears it
- **THEN** the target becomes 16 A and a settings event without temporary limit is emitted

### Requirement: Temporary limit across a restart
A temporary limit SHALL end at an absolute wall-clock time and SHALL be refused while the wall clock is not set. When restored after a restart, it SHALL apply as the lower of the permanent and temporary limits until the wall clock is set, then until its end time. It SHALL never be extended.

#### Scenario: Temporary limit without a clock
- **WHEN** the wall clock is not set and the user sets a temporary limit of 10000 mA for 3600 s
- **THEN** the command is refused with reason "clock not set"

#### Scenario: Restored before the clock is set
- **WHEN** Nova restarts with a permanent limit of 32000 mA and a temporary limit of 10000 mA ending at 1798761600 s, and no wall clock yet
- **THEN** the user limit is 10000 mA

#### Scenario: Restored higher limit without a clock
- **WHEN** Nova restarts with a permanent limit of 16000 mA and a temporary limit of 32000 mA, and no wall clock yet
- **THEN** the user limit is 16000 mA until the wall clock is set

#### Scenario: Clock set after the end time
- **WHEN** a restored temporary limit ends at 1798761600 s and the wall clock is then set to 1798765200 s
- **THEN** the permanent limit applies and a settings event without temporary limit is emitted

### Requirement: User settings boundary
Nova SHALL start from given user settings (mode, permanent limit, temporary limit) and SHALL emit the complete user settings as an event after every change, including the end of a temporary limit. A restored limit outside 6000 mA to the installer maximum SHALL be clamped into that range and reported as a warning.

#### Scenario: Restored mode Off
- **WHEN** Nova starts with mode Off while the controller charges
- **THEN** `$FS` is the first control frame after the resync and no `$FE` is sent

#### Scenario: Restored limit above the installer maximum
- **WHEN** Nova starts with a permanent limit of 40000 mA and an installer maximum of 32000 mA
- **THEN** the permanent limit is 32000 mA and a "settings clamped" warning is emitted

### Requirement: Event stream with sequence numbers
Each event SHALL carry a sequence number one greater than the previous event, and the state SHALL carry the sequence number of the last event. The event queue SHALL be bounded; on overflow the oldest events SHALL be dropped and counted, so a consumer sees a gap in the sequence numbers.

#### Scenario: Consumer reads state then events
- **WHEN** a consumer reads the state with sequence number 41 and then drains events
- **THEN** the first event it receives has sequence number 42

#### Scenario: Event overflow leaves a gap
- **WHEN** 40 events are emitted without draining and the queue holds 32
- **THEN** the first drained event has a sequence number 8 higher than the first emitted, and the dropped counter is 8

#### Scenario: Controller reboot is reported
- **WHEN** the link reports a controller reboot
- **THEN** a "controller rebooted" event is emitted with the next sequence number

### Requirement: Control invariants
For any sequence of controller bytes, ticks, commands and clock settings, Nova SHALL NOT panic and SHALL use bounded memory. It SHALL NOT send `$SC n V` with n × 1000 above the latest permitted current, and SHALL NOT send `$FE` while the mode is Off, an external stop is latched, or no resume was decided.

#### Scenario: Arbitrary control sequences
- **WHEN** random byte streams, ticks, commands, wall-clock settings and controller behaviours are applied
- **THEN** every invariant holds and no evaluation panics
