# mqtt-control Specification

## Purpose

Defines the commands that Nova accepts over MQTT: who may turn them on, their topics and payloads, what happens to old, malformed or excessive ones, and how a refusal is reported. They give what the web page gives without a PIN, and nothing more.

## Requirements

### Requirement: Commands over MQTT are off until the installer accepts them
Nova SHALL act on commands received over MQTT only while the installer option "accept commands" is on. It SHALL be off by default and after an update from an image without it. While it is off, Nova SHALL NOT subscribe to any command topic.

#### Scenario: Option off
- **WHEN** the option is off, a charge runs, and `OFF` is published on `<base>/set/charge_enabled`
- **THEN** the charge goes on and no command reaches the charger

#### Scenario: Updated unit
- **WHEN** a unit with MQTT set up is updated from an image without the option
- **THEN** the option is off and the measurements are read as before

#### Scenario: Option turned off
- **WHEN** the installer turns the option off while connected
- **THEN** no command received after the settings are stored is applied

### Requirement: Each command has its own topic under the base topic
With the option on, Nova SHALL accept on `<base>/set/`: `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct` and `session_limit_range` with a value, `charge_enabled` with `ON`, which resumes, or `OFF`, which pauses, and `boost`, `stop_boost` and `clear_session_limit` with the payload `PRESS`. No other user or installer action SHALL be reachable over MQTT.

#### Scenario: Pause and resume
- **WHEN** a charge runs, `OFF` is published on `<base>/set/charge_enabled`, and 60 s later `ON`
- **THEN** the charge pauses as after a pause on the web page, then resumes as after a resume

#### Scenario: Mode
- **WHEN** `off` is published on `<base>/set/mode`
- **THEN** mode Off is set as by the web page

#### Scenario: Current limit
- **WHEN** `10000` is published on `<base>/set/current_limit_ma`
- **THEN** the permanent limit is 10000 mA

#### Scenario: Boost for a time
- **WHEN** `7200` is published on `<base>/set/boost_s` in mode Solar
- **THEN** a Boost of 7200 s runs

#### Scenario: Boost until unplugged
- **WHEN** `PRESS` is published on `<base>/set/boost` in mode Scheduled
- **THEN** a Boost runs until the vehicle is unplugged

#### Scenario: Unknown command
- **WHEN** a message arrives on `<base>/set/installer_max_ma`
- **THEN** nothing changes and it is counted as an unknown topic

### Requirement: A command over MQTT follows the rules of the same command over HTTP
A command received over MQTT SHALL be accepted or refused by the same rules, bounds and refusal reasons as the same command over HTTP, and SHALL be stored to flash under the same write limits. It SHALL NOT bypass a cap, a gate or the minimum off time.

#### Scenario: Above the installer maximum
- **WHEN** the installer maximum is 16000 mA and `32000` is published on `<base>/set/current_limit_ma`
- **THEN** the command is refused as out of range and the limit is unchanged

#### Scenario: Resume too soon
- **WHEN** the charge was paused 10 s ago and `ON` is published on `<base>/set/charge_enabled`
- **THEN** the command is refused as "too soon" with 20 s left, and no `$FE` is sent

#### Scenario: Automation that moves the limit
- **WHEN** a different current limit is published every 1000 ms for 600000 ms
- **THEN** no more user record writes happen than for the same commands over HTTP

### Requirement: Zero removes the limit or the Boost of its topic
`0` on `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct` or `session_limit_range` SHALL remove a session limit of that kind, whatever its unit, and leave one of another kind in force. `0` on `boost_s` SHALL stop a Boost. `0` on `temporary_limit` SHALL remove the temporary limit. With nothing to remove, `0` SHALL be accepted and change nothing.

#### Scenario: Same limit again
- **WHEN** a session limit of 10000 Wh has 4000 Wh counted and `10000` is published on `<base>/set/session_limit_wh`
- **THEN** the limit is 10000 Wh and its count starts again, as over HTTP

#### Scenario: Limit of the other kind
- **WHEN** a session limit of 10000 Wh is in force and `0` is published on `<base>/set/session_limit_s`
- **THEN** the limit of 10000 Wh stays in force

#### Scenario: Boost stopped
- **WHEN** a Boost runs and `0` is published on `<base>/set/boost_s`
- **THEN** the Boost ends and the mode decides again

### Requirement: The temporary limit takes a current and a duration in one message
The payload of `temporary_limit` SHALL be a current in mA, one space, and a duration in s, or `0`.

#### Scenario: Two hours at 8 A
- **WHEN** `8000 7200` is published on `<base>/set/temporary_limit` and the clock is set
- **THEN** the temporary limit is 8000 mA for 7200 s

#### Scenario: Duration missing
- **WHEN** `8000` is published on `<base>/set/temporary_limit`
- **THEN** the command is refused as an invalid payload and nothing changes

### Requirement: Malformed commands change nothing
A value SHALL be decimal digits only, a mode one of `normal`, `off`, `solar` and `scheduled`, a press exactly `PRESS`, and `charge_enabled` exactly `ON` or `OFF`. ASCII whitespace around the payload SHALL be ignored. Any other payload, one above 32 bytes, whitespace included, or a number above 4294967295 SHALL be refused as invalid, without a panic and without a change.

#### Scenario: Number too large
- **WHEN** `4294967297` is published on `<base>/set/session_limit_wh`
- **THEN** it is refused as an invalid payload, and no limit of 1 Wh is set

#### Scenario: Decimal value
- **WHEN** `10.5` is published on `<base>/set/current_limit_ma`
- **THEN** it is refused as an invalid payload

#### Scenario: Empty payload
- **WHEN** an empty payload is published on `<base>/set/charge_enabled`
- **THEN** it is refused and the charge goes on

#### Scenario: Arbitrary bytes
- **WHEN** any byte sequence that fits in a received packet arrives on any command topic
- **THEN** the parser returns a command or a refusal and never panics

### Requirement: A retained command is never applied
A message delivered with the retain flag on a command topic SHALL be dropped, never applied, and counted with the dropped retained messages, whatever the "use retained values" option.

#### Scenario: Old resume kept by the broker
- **WHEN** the broker holds a retained `ON` on `<base>/set/charge_enabled`, the charge is paused by the user, and Nova reconnects
- **THEN** the charge stays paused

#### Scenario: Command published with the retain flag
- **WHEN** Nova is connected with MQTT 5 and `ON` is published on `<base>/set/charge_enabled` with the retain flag
- **THEN** nothing is applied

#### Scenario: Retained option on
- **WHEN** "use retained values" is on and the broker holds a retained `normal` on `<base>/set/mode` at the subscription
- **THEN** the mode is unchanged

### Requirement: Commands apply in order and their rate is bounded
Nova SHALL apply commands in the order received. In any 1000 ms it SHALL apply at most 4 stops, which are a pause (`OFF` on `charge_enabled`) and mode `off`, and at most 4 other commands, and SHALL refuse the rest as busy, without keeping them for later. A command that the control loop does not answer in time SHALL be refused and never applied later.

#### Scenario: Two commands together
- **WHEN** `solar` on `mode` and then `PRESS` on `boost` arrive in the same packet
- **THEN** the mode is Solar and the Boost runs

#### Scenario: Command during the connection
- **WHEN** a command arrives after Nova subscribed to the command topic and before its connection steps are over
- **THEN** it is handled like any other command, and not counted as an unknown topic

#### Scenario: Control loop silent
- **WHEN** the control loop does not answer a command within its time
- **THEN** the command is refused as `outcome_unknown`, and is not applied when the loop runs again

#### Scenario: Pause after a burst
- **WHEN** a charge runs, and 10 current limits and then `OFF` on `charge_enabled` arrive within one second
- **THEN** the charge is paused

#### Scenario: Flood of commands during a charge
- **WHEN** a charge runs with load shedding on, meter values arrive every second, and 200 command messages per second arrive for 300 s
- **THEN** the worst gap between two RAPI frames stays below 2000 ms, load shedding keeps its inputs live, no meter value is older than 2000 ms when Nova decodes it, and a mode Off sent over HTTP is applied and stored within 1000 ms

#### Scenario: Stop while other commands wait
- **WHEN** four other commands wait for the control loop and `OFF` arrives on `<base>/set/charge_enabled`
- **THEN** the pause is not refused as busy

#### Scenario: Factory reset under way
- **WHEN** a factory reset holds the command path and a command arrives over MQTT
- **THEN** it is refused as busy and not applied

### Requirement: A refused command is reported with its reason
Nova SHALL publish each refusal on `<base>/command_refused`, not retained, as a JSON object with `event_type` `refused`, `command` and `reason`, and with the bounds, the gates or the time to wait that the HTTP answer gives. The reason SHALL be the error code of the HTTP API, or `invalid_payload`. At most one refusal of a stop and one of another command SHALL be published per 1000 ms.

#### Scenario: Resume too soon
- **WHEN** a resume is refused as "too soon" with 20 s left
- **THEN** `command_refused` carries `charge_enabled`, `too_soon` and `retry_after_s` 20

#### Scenario: Accepted command
- **WHEN** a command is accepted
- **THEN** nothing is published on `command_refused`, and the changed settings are published within 2000 ms

#### Scenario: Closed gate
- **WHEN** a resume is refused because the heartbeat is lost
- **THEN** `command_refused` carries `charge_enabled`, `gate_closed` and the gate `heartbeat_unavailable`

### Requirement: Vehicle limits can be set over MQTT
With "accept commands" on, a number on `<base>/set/session_limit_soc_pct` SHALL set a limit in %, and one on `<base>/set/session_limit_range` a limit in the unit chosen for the range. Each SHALL be refused as `vehicle_value_unavailable` while its value is not available, except a reached limit asked again.

#### Scenario: Eighty percent
- **WHEN** the state of charge is available and `80` is published on `<base>/set/session_limit_soc_pct`
- **THEN** the session limit is 80 %

#### Scenario: Range in miles
- **WHEN** the unit is miles, the range is available and `200` is published on `<base>/set/session_limit_range`
- **THEN** the session limit is 200 mi

#### Scenario: Car silent
- **WHEN** the state of charge is not available and `80` is published on `<base>/set/session_limit_soc_pct`
- **THEN** `command_refused` carries `session_limit_soc_pct` and `vehicle_value_unavailable`, and the limit in force is unchanged

#### Scenario: Automation that repeats the limit
- **WHEN** a limit of 80 % is reached and `80` is published again on `<base>/set/session_limit_soc_pct`, the state of charge being available or not
- **THEN** nothing is refused, the limit stays reached and the charge stays paused

#### Scenario: Removed without a value
- **WHEN** a limit of 80 % is in force, the state of charge is not available, and `0` is published on `<base>/set/session_limit_soc_pct`
- **THEN** no limit is in force
