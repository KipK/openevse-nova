# charge-constraints Specification

## Purpose

Defines how Nova decides the permitted charging current and whether charging may run, from every current cap and permission gate, so that no input can raise the current above another active limit or reopen a closed gate, and the user can see what is limiting the charge.

## Requirements

### Requirement: Current caps are min-combined
The permitted current SHALL be the minimum, in mA, of every active cap: installer maximum, controller maximum, cable cap, user limit, comms-loss fallback, load shedding and solar. No source SHALL be able to override another by priority.

#### Scenario: Most restrictive cap wins
- **WHEN** the installer maximum is 32000 mA, the cable cap 20000 mA and the user limit 16000 mA
- **THEN** the permitted current is 16000 mA

#### Scenario: Optional cap absent
- **WHEN** no cable cap is reported (unplugged or PP not active) and the other caps are 32000 mA and 16000 mA
- **THEN** the permitted current is 16000 mA

#### Scenario: Load shedding below the user limit
- **WHEN** the user limit is 16000 mA and the load shedding cap is 11000 mA
- **THEN** the permitted current is 11000 mA with binding source "load shedding"

#### Scenario: Solar below the user limit
- **WHEN** the mode is Solar, the user limit is 16000 mA, the load shedding cap 20000 mA and the solar cap 9000 mA
- **THEN** the permitted current is 9000 mA with binding source "solar"

#### Scenario: Solar and load shedding tie
- **WHEN** the solar cap and the load shedding cap are both 0 mA
- **THEN** the binding source is "load shedding"

### Requirement: Installer maximum is mandatory
Every resolution SHALL include the installer maximum. An installer maximum below 6000 mA SHALL close the "installer configuration invalid" gate.

#### Scenario: Invalid installer maximum
- **WHEN** the installer maximum is 0 mA
- **THEN** charging is not allowed and the closed gate "installer configuration invalid" is reported

### Requirement: Limiting reason is exposed
Each resolution SHALL report the binding cap (source and value in mA) and the list of every cap with its source, value and status (fresh, stale, absent). When caps tie, the binding source SHALL be chosen by a fixed, documented order.

#### Scenario: Limited by cable
- **WHEN** the caps are installer 32000 mA, cable 20000 mA, user 32000 mA
- **THEN** the binding cap is reported as source "cable", 20000 mA

#### Scenario: Tie between caps
- **WHEN** the installer maximum and the user limit are both 16000 mA and lowest
- **THEN** the same binding source is reported on every evaluation of these inputs

### Requirement: Permission gates are AND-ed
Charging SHALL be allowed only when every gate is open. Gates: mode Off, controller fault, heartbeat unavailable, unsupported controller, installer configuration invalid, permitted current below 6000 mA, firmware update, session limit reached, waiting for the schedule, RFID access required, waiting for a manual start. Every closed gate SHALL be reported. No cap or request SHALL reopen a closed gate.

#### Scenario: Mode Off and controller fault together
- **WHEN** the mode is Off and the controller reports a GFCI fault
- **THEN** charging is not allowed and both closed gates are reported

#### Scenario: Higher user limit does not reopen a gate
- **WHEN** the mode is Off and the user raises the limit to 32000 mA
- **THEN** charging is still not allowed

#### Scenario: Firmware update gate
- **WHEN** a firmware update hold is in force and every other gate is open
- **THEN** charging is not allowed, the target is pause, and the closed gate "firmware update" is reported

#### Scenario: Session limit gate
- **WHEN** a session limit is reached and every other gate is open
- **THEN** charging is not allowed, the target is pause, and the closed gate "session limit reached" is reported

#### Scenario: Schedule gate
- **WHEN** the mode is Scheduled, no slot is in force, the sun option is off, and every other gate is open
- **THEN** charging is not allowed, the target is pause, and the closed gate "waiting for the schedule" is reported

#### Scenario: Badge and schedule
- **WHEN** RFID access is required outside a slot with the sun option off in Scheduled mode
- **THEN** both gates are reported, a badge opens only RFID, and the target stays pause

#### Scenario: Missing permission
- **WHEN** only the RFID gate is closed and the permitted current is 16000 mA
- **THEN** the permitted current stays 16000 mA and the target is pause

#### Scenario: Manual start and load shedding
- **WHEN** a car waits for a manual start while load shedding allows 0 mA
- **THEN** both gates are reported, a start opens only the manual one, and the target stays pause

### Requirement: Per-source freshness
Each measured input (controller maximum, cable cap, controller fault state) SHALL carry its observation time and a per-source maximum age. A stale input SHALL be replaced by its source's safe value: for the controller maximum and cable cap, the lower of 6000 mA and the last observed value (6000 mA if never observed); "fault present" for the fault state. Refreshing one source SHALL NOT refresh another.

#### Scenario: Stale cable cap
- **WHEN** the cable cap of 20000 mA was last observed 120000 ms ago and its maximum age is 90000 ms
- **THEN** the cable cap counts as 6000 mA with status "stale" and the permitted current is at most 6000 mA

#### Scenario: Fresh controller maximum does not refresh the cable cap
- **WHEN** the controller maximum was observed 1000 ms ago and the cable cap 120000 ms ago
- **THEN** only the cable cap is stale

#### Scenario: Ageing a reading below the safe value does not raise
- **WHEN** the controller maximum of 5000 mA becomes stale
- **THEN** it counts as 5000 mA with status "stale", not 6000 mA, and the target stays paused

#### Scenario: Stale fault state
- **WHEN** the controller fault state has not been observed within its maximum age
- **THEN** the "controller fault" gate is closed with status "stale"

### Requirement: Comms loss caps at the heartbeat fallback
While the RAPI link is down, the resolver SHALL apply a comms-loss cap of 6000 mA with reason "controller link lost (heartbeat fallback)". When the link is up again the cap SHALL be removed.

#### Scenario: Link lost during charge
- **WHEN** the link goes down while the permitted current is 16000 mA
- **THEN** the permitted current becomes 6000 mA with binding source "comms loss"

#### Scenario: Link restored
- **WHEN** the link is up again and all other inputs are fresh
- **THEN** the comms-loss cap is absent and the permitted current returns to the minimum of the other caps

### Requirement: User limit, permanent or temporary
The user limit SHALL be the temporary limit while the current time is before its end time, and the permanent limit otherwise. Changing the user limit SHALL take effect on the next resolution.

#### Scenario: Temporary limit ends
- **WHEN** the permanent limit is 32000 mA, the temporary limit 10000 mA ends at t = 7200000 ms, and the resolver runs at t = 7200000 ms
- **THEN** the user limit is 32000 mA

#### Scenario: User lowers the limit during charge
- **WHEN** the permitted current is 16000 mA and the user sets a permanent limit of 10000 mA
- **THEN** the next resolution permits 10000 mA

### Requirement: Controller target conversion
The resolution SHALL include a controller target: run with whole amps equal to the permitted mA divided by 1000 rounded down, or pause. Below 6000 mA, or with any gate closed, the target SHALL be pause. The target SHALL NOT be rounded up.

#### Scenario: Rounding down
- **WHEN** the permitted current is 15999 mA and every gate is open
- **THEN** the target is run at 15 A

#### Scenario: Below the J1772 minimum
- **WHEN** the permitted current is 5999 mA
- **THEN** the target is pause with the closed gate "below minimum current"

### Requirement: Resolver invariants
For every input the resolver SHALL return without panicking. The permitted current SHALL not exceed any active cap or safe value and SHALL equal the binding cap's value. Adding an optional cap, lowering a cap, losing the link, closing a gate or making an input stale SHALL never raise it. With the link down it SHALL be at most 6000 mA. A run target SHALL be 6 to 255 A.

#### Scenario: Arbitrary inputs
- **WHEN** the resolver is evaluated on randomly generated inputs, including 0 mA, u32::MAX mA and times near u64::MAX ms
- **THEN** every invariant holds and no evaluation panics

#### Scenario: Observation time in the future
- **WHEN** a cable cap reading has an observation time 5000 ms later than the current time
- **THEN** the reading is treated as stale and replaced by its safe value

### Requirement: Heartbeat availability input
The heartbeat-available input SHALL come from the link's per-boot verification and SHALL close the "heartbeat unavailable" gate whenever it is false, including right after a controller reboot or link loss and until the next verified echo.

#### Scenario: Controller rebooted
- **WHEN** the link reports a controller reboot and has not yet verified the heartbeat
- **THEN** charging is not allowed and the closed gate "heartbeat unavailable" is reported

### Requirement: The load shedding cap ages towards its fallback
The load shedding cap SHALL be fresh at its value in force while every input it needs is live, and stale otherwise: 0 mA for the fallback `stop`, at most 6000 mA and never above its value in force for the fallback `min`. It SHALL be absent while shedding is disabled, and after shedding is enabled until the readings give a first value. Only solar SHALL follow it in the tie order. A load shedding cap below 6000 mA SHALL pause the charge through the gate "below minimum current", like any other cap.

#### Scenario: Load shedding stop
- **WHEN** the load shedding fallback `stop` is in force and every gate is otherwise open
- **THEN** the target is pause, the only closed gate is "below minimum current" and the binding cap is "load shedding", 0 mA

#### Scenario: Fallback min after a low cap
- **WHEN** the applied load shedding cap was 4000 mA and the fallback `min` starts
- **THEN** the load shedding cap is 4000 mA with status "stale" and the target stays paused

#### Scenario: Tie with the user limit
- **WHEN** the user limit and the load shedding cap are both 16000 mA and lowest
- **THEN** the binding source is "user"

#### Scenario: Tie with the solar cap
- **WHEN** the load shedding cap and the solar cap are both 6000 mA and lowest
- **THEN** the binding source is "load shedding"

### Requirement: The solar cap exists only in mode Solar
The solar cap SHALL be active while the sun decides, and absent otherwise. The sun decides in mode Solar, and in mode Scheduled as "The sun may decide outside the slots" says; never during a Boost. It SHALL be 0 mA or at least 6000 mA. Handing the decision to the sun SHALL never raise the permitted current.

#### Scenario: Mode Normal
- **WHEN** the mode is Normal and the solar option is on, with any grid reading
- **THEN** the solar cap is absent and the permitted current is the same as with the option off

#### Scenario: Never above the other caps
- **WHEN** any sequence of readings, limits and faults is run in mode Solar
- **THEN** in every control turn the permitted current is at most the lowest of the other caps of that turn

#### Scenario: Start of a slot
- **WHEN** the sun decides in mode Scheduled and a slot starts with the goal not reached
- **THEN** the solar cap is absent from that control turn on, and every other cap applies

#### Scenario: Start of a slot with the goal reached
- **WHEN** the sun decides in mode Scheduled at 8 A, the goal is reached, and a slot starts
- **THEN** the solar cap stays active and the current does not rise
