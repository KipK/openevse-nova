# mqtt Specification

## Purpose

Defines Nova's MQTT transport. Nova connects to a broker and keeps the connection. It receives one raw number per measurement topic and hands it onward through a volatile interface. It publishes its state and its availability; the commands are in `mqtt-control` and the announcements to Home Assistant in `home-assistant-discovery`. It does this without sending RAPI, without writing flash and without taking the heap below its floor.

## Requirements

### Requirement: Nova connects to the configured broker
When MQTT is enabled and stored, Nova SHALL connect to the configured broker once the station network has an address, with the configured protocol (MQTT 5 by default, or MQTT 3.1.1), a clean session, a 30 s keepalive, the configured client id, and the user and password when set. MQTT SHALL never be required for charging.

#### Scenario: Station network lost
- **WHEN** the station network goes down while connected
- **THEN** the session ends, no attempt is made until the station has an address again, and charging is unaffected

#### Scenario: Broker set to MQTT 3.1.1
- **WHEN** the installer stores the protocol `3.1.1` and the broker accepts it
- **THEN** Nova connects with MQTT 3.1.1, with the same last will, and retained replays are handled as under MQTT 5: dropped, or marked retained when the installer allows them

### Requirement: Reconnection uses a bounded backoff
After a failed attempt or a lost session Nova SHALL retry after 2 s, doubling up to 60 s with jitter, and SHALL go back to 2 s after a session that stayed up for 60 s. A refused connection (bad credentials or not authorized) SHALL wait 60 s before the next attempt.

#### Scenario: Broker restarted
- **WHEN** the broker stops for 30 s and starts again while Nova is connected
- **THEN** Nova reconnects within 60 s of the broker's return, without a restart, and charging is unaffected

#### Scenario: Wrong password
- **WHEN** the broker refuses the connection as not authorized
- **THEN** the MQTT status shows `refused_auth` and Nova attempts again no sooner than 60 s later

### Requirement: Availability uses a retained last will
Nova SHALL connect with a last will of `offline` on `<base>/availability`, retained. It SHALL publish `online` there, retained, once the values of its state are published in the session, and at most 10 s after its subscriptions. A settings change SHALL end the session with a normal disconnect, without the will, after publishing `offline` there, retained, on the base topic of the session that ends; a factory reset SHALL do the same when a session is up, on a best effort within one second.

#### Scenario: Nova loses power
- **WHEN** Nova loses power while connected
- **THEN** the broker publishes `offline` on `<base>/availability` within 60 s

#### Scenario: Disabled while connected
- **WHEN** MQTT is disabled, or the broker or base topic changes, while connected
- **THEN** `offline` is published, retained, on `<old base>/availability` within one second, the session ends with a normal disconnect, and no will is sent

#### Scenario: Connected
- **WHEN** Nova connects
- **THEN** `<base>/availability` holds `online`, retained

#### Scenario: State changed during a cut
- **WHEN** the charge is paused, the session is lost, the charge resumes, and Nova connects again
- **THEN** `status` publishes `charging` before `availability` publishes `online`

#### Scenario: Slow broker
- **WHEN** the values are not all out 10 s after the subscriptions
- **THEN** `online` is the next message, right after the one being sent at that time

### Requirement: Measurement payloads are raw numbers
Nova SHALL subscribe at QoS 0 to each configured measurement topic: grid power, grid current on L1, L2 and L3, grid voltage, the dynamic power limit, battery power and solar power for the car. It SHALL parse each payload as a raw decimal number: optional ASCII whitespace (space, tab, CR, LF), an optional sign, digits, an optional fraction, then optional whitespace. The value SHALL be in thousandths of the unit, with extra decimals truncated toward zero, and the parse SHALL use no floating point.

#### Scenario: Integer current
- **WHEN** the payload `12` arrives on the grid current L1 topic
- **THEN** the L1 reading is 12000

#### Scenario: Negative power with decimals
- **WHEN** the payload ` -1234.5678 ` arrives on the grid power topic
- **THEN** the grid power reading is -1234567

#### Scenario: Dynamic power limit
- **WHEN** the payload `6000` arrives on the dynamic power limit topic
- **THEN** the dynamic power limit reading is 6000000

#### Scenario: Battery power
- **WHEN** the payload `-800` arrives on the battery power topic
- **THEN** the battery power reading is -800000

#### Scenario: Solar power for the car
- **WHEN** the payload `3120.5` arrives on the topic of the solar power for the car
- **THEN** its reading is 3120500

### Requirement: Other payloads give an error code
Any payload outside that grammar SHALL give an error code: `too_long` above 32 bytes, `out_of_range` beyond the 32-bit signed range, otherwise `not_a_number`. The parser SHALL never panic.

#### Scenario: Source unavailable
- **WHEN** the payload `unavailable` arrives on the grid power topic
- **THEN** the grid power reading is the error `not_a_number`

#### Scenario: JSON payload
- **WHEN** the payload `{"current":12}` arrives on the L1 topic
- **THEN** the L1 reading is the error `not_a_number`

#### Scenario: Arbitrary bytes
- **WHEN** any byte sequence of length 0 to 1024 is parsed
- **THEN** the parser returns a value or an error and never panics

### Requirement: Each quantity keeps only its latest reading, in RAM
For each quantity Nova SHALL keep only the latest reading in RAM, with its value or its error, its monotonic receive time and whether a retained message stored it, readable from either core. An error SHALL replace the earlier value. A reading's receive time SHALL never be earlier than the previous one's. Nothing received on a measurement topic SHALL be written to flash.

#### Scenario: Error after a value
- **WHEN** `12` and then `unknown` arrive on the L1 topic
- **THEN** the L1 reading is the error `not_a_number`, and 12000 is no longer reported as the latest

#### Scenario: Restart
- **WHEN** Nova restarts
- **THEN** every reading is empty until a new message arrives

#### Scenario: Ten minutes of readings
- **WHEN** every measurement topic receives one message per second for 10 minutes
- **THEN** no record store runs and the `nvs` erase count is unchanged

### Requirement: Retained replays are dropped unless the installer allows them
With "use retained values" off, a retained measurement message SHALL be dropped and counted. With it on, it SHALL update the reading, marked retained; only a live message SHALL clear the mark. In a session, a retained message SHALL NOT replace a reading stored by a live message of that session. A retained message on the dynamic power limit topic SHALL update its reading, marked retained, whatever the option; so SHALL one on a vehicle topic. One on the overrun signal topic SHALL be dropped.

#### Scenario: Retained value at subscription
- **WHEN** "use retained values" is off, the grid power topic holds a retained `5000` and Nova subscribes
- **THEN** the grid power reading stays empty, and the dropped-retained count is 1

#### Scenario: Live value after a retained one
- **WHEN** "use retained values" is off and a live `4200` follows the retained `5000`
- **THEN** the grid power reading is 4200000, not marked retained

#### Scenario: Retained value allowed
- **WHEN** "use retained values" is on, the grid power topic holds a retained `5000` and Nova subscribes
- **THEN** the grid power reading is 5000000, marked retained, and the dropped-retained count is unchanged

#### Scenario: Live value clears the mark
- **WHEN** "use retained values" is on and a live `4200` follows the retained `5000`
- **THEN** the grid power reading is 4200000, not marked retained

#### Scenario: Retained after a live value in the same session
- **WHEN** "use retained values" is on and a retained message arrives after a live `4200` of the same session
- **THEN** the reading stays 4200000, not marked retained, and the dropped-retained count grows by 1

#### Scenario: Option turned on
- **WHEN** the grid power reading is a live 4200000 and the installer stores "use retained values" on
- **THEN** the reading is empty at once, and the broker's retained value replayed to the new session is stored marked retained, never as live

#### Scenario: Retained dynamic power limit with the option off
- **WHEN** "use retained values" is off and the dynamic power limit topic holds a retained `4000` when Nova subscribes
- **THEN** the dynamic power limit reading is 4000000, marked retained, and the dropped-retained count is unchanged

#### Scenario: Retained vehicle value with the option off
- **WHEN** "use retained values" is off and the state of charge topic holds a retained `62` when Nova subscribes
- **THEN** its reading is 62000, marked retained, and the dropped-retained count is unchanged

#### Scenario: Retained overrun signal
- **WHEN** "use retained values" is on and the overrun signal topic holds a retained `ON` when Nova subscribes
- **THEN** its reading stays empty and the dropped-retained count is 1

### Requirement: The hand-off never presents a retained reading as live
The volatile interface SHALL give a reading's receive time only together with its kind, live or retained. It SHALL count live readings stored apart from retained ones. It SHALL return every reading and the settings revision in one read.

#### Scenario: Replay after a reconnect
- **WHEN** "use retained values" is on, a live `4200` is the grid power reading, and the session reconnects and receives a retained `5000`
- **THEN** the reading is 5000000 with a receive time of kind retained, and the live count of grid power is unchanged

#### Scenario: Read across a settings change
- **WHEN** a consumer reads the readings, the installer stores new MQTT settings, and the consumer reads again
- **THEN** the second read carries another settings revision and every reading is empty

### Requirement: A settings change clears every reading
When new MQTT settings are stored, Nova SHALL clear every reading at once, in every connection state, before any new session starts. No reading received before the change SHALL be reported after it.

#### Scenario: Topic moved
- **WHEN** the L1 reading is 12000 and the installer stores another L1 topic
- **THEN** the L1 reading is empty until a message arrives on the new topic

#### Scenario: Settings stored during an upload
- **WHEN** MQTT is `yielded` for an upload, the L1 reading is 12000, and the installer stores another L1 topic
- **THEN** the L1 reading is empty at once, and stays empty until a message arrives on the new topic after MQTT resumes

### Requirement: Nova publishes its state at a bounded rate
While connected, Nova SHALL publish each value of its state on its own topic under `<base>/`, with a raw payload at QoS 0: `status` retained, every other topic not retained. A topic SHALL be published when its value changes, at most once per 5000 ms, and again 60000 ms after its last publication. An accepted command SHALL free the topics of the settings from the 5000 ms once. A value that becomes null or stale SHALL be published as `None`. Publication SHALL write nothing to flash.

#### Scenario: Fast-changing current
- **WHEN** the measured current changes every second for 60 s
- **THEN** `current_ma` is published at most 12 times in that minute

#### Scenario: Two limits in a row
- **WHEN** a command changes the current limit 2 s after another one
- **THEN** `current_limit_ma` publishes the second value within 2000 ms of its command

#### Scenario: Stale snapshot
- **WHEN** the state's status is `unknown` because the snapshot is stale
- **THEN** `status` publishes `unknown` and the topics of the measurements publish `None`

#### Scenario: Value known again
- **WHEN** the current was published as `None` and a fresh reading gives 16000 mA
- **THEN** `current_ma` publishes `16000`

### Requirement: Measurement messages never act on the charger
Messages received on a measurement or vehicle topic SHALL only update the readings and the MQTT status, never queue a command or change a cap, a gate, a mode or a setting. The MQTT client SHALL NOT send RAPI frames. The only commands it hands to the charger SHALL be those of `mqtt-control`. Only the control turn SHALL act on the readings, by the rules of `grid-measurement`, `rapi-link`, `load-shedding`, `solar-divert`, and for the vehicle topics `session-limits`.

#### Scenario: Message on a measurement topic during a charge
- **WHEN** load shedding is disabled, a charge runs in mode Normal and measurement messages arrive on topics other than the voltage
- **THEN** the RAPI frames sent are those of the polling and control schedule alone, and the charge current is unchanged

#### Scenario: Message on a vehicle topic
- **WHEN** a charge runs without a limit by state of charge or range, and messages arrive on every vehicle topic
- **THEN** the RAPI frames sent and the charge current are unchanged

### Requirement: An MQTT session never takes the heap below the floor
Nova SHALL take the session's memory only if at least the HTTP heap floor stays free after it, and SHALL free it when the session ends. A refused allocation SHALL be reported as `no_memory` and retried with the backoff, never by a reset, and the readings SHALL keep their receive times. With MQTT connected, a firmware upload SHALL still be admitted beside 2 event streams on a station unit.

#### Scenario: Low heap
- **WHEN** a connection attempt finds that its buffers would leave less than the floor
- **THEN** no connection is made, the status shows `no_memory`, the readings keep their receive times so their age grows, the unit does not reset, and the attempt is retried after the backoff

#### Scenario: Upload beside two streams and MQTT
- **WHEN** MQTT is connected and 2 event streams are open on a station unit, and the installer uploads a firmware image
- **THEN** the MQTT session ends before the upload is admitted, and the upload is admitted and runs

### Requirement: A firmware upload ends the MQTT session until the restart
Once a firmware upload has passed its authorization and step-up PIN checks, and before it takes its memory, Nova SHALL end the MQTT session without a normal disconnect, so that the broker publishes the last will, and SHALL free its memory within 500 ms, or else refuse the upload as busy. While the upload runs, and after it succeeded until the restart, Nova SHALL make no MQTT attempt and SHALL report the connection state `yielded`. The readings SHALL keep their receive times.

#### Scenario: Upload with MQTT disabled
- **WHEN** MQTT is disabled and the installer uploads a firmware image beside 2 event streams
- **THEN** the upload is admitted without waiting for MQTT

#### Scenario: Upload while connected
- **WHEN** MQTT is connected and the installer uploads a firmware image
- **THEN** the session ends before the upload is admitted, the status shows `yielded`, the broker publishes `offline` on `<base>/availability` within 5 s, no MQTT attempt is made until the restart, and the grid power reading keeps its receive time

### Requirement: Only an authorized upload ends the MQTT session
An upload request refused before its step-up PIN matched, or refused because another upload runs, SHALL neither end nor resume the MQTT session.

#### Scenario: Upload with a wrong PIN
- **WHEN** MQTT is connected and an upload request carries a wrong step-up PIN
- **THEN** the upload is refused and the MQTT session stays connected

#### Scenario: Second upload during an upload
- **WHEN** an upload runs with MQTT yielded and a second upload request arrives
- **THEN** the second request is refused and MQTT stays `yielded` until the first upload ends

### Requirement: MQTT resumes after an upload that does not restart Nova
When a firmware upload is refused, fails or is abandoned after the MQTT session ended for it, Nova SHALL start a connection attempt within 2000 ms of the moment the upload's memory is freed, without the backoff, and SHALL make no attempt while any of that memory remains.

#### Scenario: Upload abandoned
- **WHEN** MQTT was connected and the upload client disconnects before the end of the image
- **THEN** Nova makes no attempt while the upload's work block or update still exists, and starts one within 2000 ms of their release

#### Scenario: Upload refused
- **WHEN** MQTT is connected and an upload is refused after the session ended
- **THEN** Nova starts a connection attempt within 2000 ms of the refusal

### Requirement: A broker flood never delays control or a stored Off
The work on received messages SHALL be bounded per turn and SHALL yield to the other core-0 tasks. Under MQTT 5 Nova SHALL announce 512 bytes as its maximum packet size. An inbound packet above 512 bytes that the broker sends anyway SHALL end the session and be counted as oversized or malformed (the client library does not tell them apart).

#### Scenario: Flood during a charge
- **WHEN** a charge runs and the broker sends 200 messages per second on the measurement topics for 5 minutes, and the user sets mode Off
- **THEN** the worst gap between two RAPI frames stays below 2000 ms, the Off is stored within 1000 ms, and `GET /api/v1/state` keeps answering

#### Scenario: Oversized packet under MQTT 3.1.1
- **WHEN** the protocol is `3.1.1` and a 2000-byte message is published on a measurement topic
- **THEN** the session ends, the oversized-or-malformed count increases, and Nova reconnects with the backoff

#### Scenario: Oversized message under MQTT 5
- **WHEN** the protocol is `5` and a 2000-byte message is published on a measurement topic
- **THEN** the broker withholds it, the session stays connected, and the reading is unchanged

### Requirement: Topics of the charge
Nova SHALL publish `status`, `pause_reason`, `resume_in_s`, `vehicle_connected`, `closed_gates`, `fault_code`, `link`, `warnings`, `current_ma`, `power_w`, `voltage_mv`, `temperature_ddegc`, `session_wh`, `session_charge_time_s`, `total_wh` and `wifi_rssi_dbm`, with the values and codes of the HTTP state document.

#### Scenario: Paused by the user
- **WHEN** the user pauses the charge
- **THEN** `status` publishes `paused` and `pause_reason` publishes `user_pause`

#### Scenario: Charging
- **WHEN** a charge runs and nothing pauses it
- **THEN** `pause_reason` and `closed_gates` publish `none`

### Requirement: The charge enabled state
Nova SHALL publish `charge_enabled`: `OFF` while only a resume, permission or leaving mode Off lets the car charge (mode Off, a user pause, a reached session limit, RFID closed, a wait for a manual start), `ON` otherwise, also while Nova waits by itself (closed gate, minimum off time, schedule, sun), and `None` while `status` is `unknown`. While `status` is `fault` or `disabled` there is no pause reason: a user pause then reads `ON` until the status says it again.

#### Scenario: User pause reads off
- **WHEN** the user paused the charge, with or without a car connected, also while a gate is closed or the minimum off time runs
- **THEN** once the controller sleeps, `charge_enabled` publishes `OFF`

#### Scenario: Stopped by something else
- **WHEN** mode Off is set, the controller was stopped by something else, or the session limit is reached
- **THEN** `charge_enabled` publishes `OFF`

#### Scenario: Nova waits by itself
- **WHEN** nothing but a closed gate other than RFID and the manual start, the minimum off time, the schedule or the sun keeps the car from charging
- **THEN** `charge_enabled` publishes `ON`

#### Scenario: Controller unknown
- **WHEN** `status` is `unknown`
- **THEN** `charge_enabled` publishes `None`

#### Scenario: Permission missing
- **WHEN** a connected car waits for a badge and status is known
- **THEN** the switch shows `OFF` and `closed_gates` includes `rfid`

#### Scenario: Home Assistant start
- **WHEN** commands are enabled, only RFID is closed and Home Assistant sends a live `ON` for the connected car after minimum off time
- **THEN** with remote start off Nova reports `gate_closed` and stays `OFF`, and with it on Nova grants access and publishes `ON`

#### Scenario: Waiting for a manual start
- **WHEN** a connected car waits by `manual-start`, commands are enabled, and Home Assistant sends a live `ON`
- **THEN** `charge_enabled` read `OFF` before, Nova accepts the start, and it publishes `ON`

#### Scenario: Start with an unknown presence
- **WHEN** a car waits by `manual-start` under the boot lock, `vehicle_connected` publishes `None`, and Home Assistant sends a live `ON`
- **THEN** Nova accepts the start

#### Scenario: Retained start
- **WHEN** a retained `ON` arrives while a car waits by `manual-start`
- **THEN** it is dropped and the car still waits

### Requirement: Topics of the limits and modes
Nova SHALL publish `mode`, `current_limit_ma`, `temporary_limit_ma`, `temporary_limit_left_s`, `permitted_ma`, `limited_by`, `installer_max_ma`, `boost`, `boost_left_s`, `session_limit_kind`, `session_limit_wh`, `session_limit_used_wh`, `session_limit_s`, `session_limit_used_s` and `session_limit_reached`. A limit or a Boost that is not in force SHALL read `0`, and the kind `none`.

#### Scenario: Boost until unplugged
- **WHEN** a Boost without a time runs
- **THEN** `boost` publishes `ON` and `boost_left_s` publishes `None`

#### Scenario: Time limit
- **WHEN** a session limit of 7200 s has 1800 s counted
- **THEN** `session_limit_kind` is `time`, `session_limit_s` 7200, `session_limit_used_s` 1800, and `session_limit_wh` 0

### Requirement: Topics of the options
Nova SHALL publish `solar_state`, `solar_reason`, `solar_hold_left_s`, `solar_current_ma`, `solar_power_w` and `battery_power_w` only while solar charging is on; `shedding_state`, `shedding_reason`, `shedding_current_ma` and `shedding_power_limit_w` only while load shedding is on; `grid_power_w` while either is on; and `schedule_in_slot`, `schedule_goal_reached`, `schedule_goal_wh`, `schedule_next_change_s` and `schedule_slots` only while the schedule is on.

#### Scenario: Options off
- **WHEN** the three options are off
- **THEN** none of these topics is published

#### Scenario: Next slot
- **WHEN** the schedule is on, no slot runs, and the next one starts in 2 h
- **THEN** `schedule_in_slot` publishes `OFF` and `schedule_next_change_s` publishes `7200`

#### Scenario: Random delay of a start
- **WHEN** it is 22:05 in a slot from 22:00 whose start is delayed to 22:17
- **THEN** `schedule_in_slot` publishes `OFF` and `schedule_next_change_s` publishes `720`

### Requirement: The schedule slots are published as one line
`schedule_slots` SHALL hold the stored slots in their order, separated by commas, or `none`. A slot SHALL be the days it starts, as digits from 1 (Monday) to 7 (Sunday), one space, then its local start and end as `HH:MM-HH:MM`. As in the HTTP API, an end that is not after the start is on the next day.

#### Scenario: Nights and week-end
- **WHEN** the schedule holds Monday to Friday from 22:00 to 06:00, and Saturday and Sunday from 00:00 to 00:00
- **THEN** `schedule_slots` publishes `12345 22:00-06:00,67 00:00-00:00`

### Requirement: Payload formats of the state
Numbers SHALL be decimal integers in the unit that the topic name ends with, or for `vehicle_range` and `session_limit_range` in the unit chosen for the range, true or false values `ON` or `OFF`, and codes those of the HTTP API. `closed_gates` and `warnings` SHALL be codes separated by commas, or `none`, of at most 255 bytes; codes that do not fit SHALL be replaced by a final `more`.

#### Scenario: Two gates closed
- **WHEN** the mode is Off and the heartbeat is lost
- **THEN** `closed_gates` publishes `mode_off,heartbeat_unavailable`

#### Scenario: Every warning at once
- **WHEN** every warning is active
- **THEN** `warnings` is at most 255 bytes, holds whole codes only and ends with `more`

### Requirement: Durations do not flood the broker
A remaining time SHALL be published when it starts, when it ends, when it changes by more than 5 s other than by elapsing, and every 60000 ms. It SHALL read `0` while nothing runs. A charging time SHALL be published at most once per 60000 ms, and when the charge starts or stops.

#### Scenario: Boost of one hour
- **WHEN** a Boost of 3600 s runs to its end
- **THEN** `boost_left_s` is published at most 62 times, the first with 3600 and the last with 0

#### Scenario: Charging time
- **WHEN** a charge runs for 600 s without a change of status
- **THEN** `session_charge_time_s` is published at most 11 times

### Requirement: A refused optional subscription keeps the session
Nova SHALL subscribe to the measurement topics first. When the broker refuses the command topic, `homeassistant/status`, a vehicle topic or the overrun signal topic, or does not answer within 10 s, Nova SHALL keep the session, record the last error `refused`, and go on reading measurements and publishing. It SHALL ask again only in the next session.

#### Scenario: Command topic refused
- **WHEN** commands are accepted in the settings, load shedding is on, and the broker refuses the command topic
- **THEN** the session stays connected, load shedding keeps its inputs live, the values are published, and the MQTT status tells that commands are refused

#### Scenario: Start topic refused
- **WHEN** the broker refuses `homeassistant/status`
- **THEN** the session stays connected and the announcements are published

#### Scenario: Vehicle topic refused
- **WHEN** load shedding is on, four vehicle topics are set, and the broker refuses one or does not answer for it
- **THEN** the session stays connected, load shedding keeps its inputs live, the other vehicle topics are read, and `installer/vehicle` names the one refused

#### Scenario: Overrun signal topic refused
- **WHEN** load shedding is on, the overrun signal topic is set, and the broker refuses it or does not answer for it
- **THEN** the session stays connected, load shedding keeps its inputs live, the signal is not on, and the MQTT status shows the last error `refused`

### Requirement: Topics of the vehicle
Nova SHALL publish `vehicle_soc_pct` and `session_limit_soc_pct` only while the state of charge source is set, `vehicle_range` and `session_limit_range` only while the range source is, `vehicle_charge_time_left_s` and `vehicle_charge_limit_pct` only while theirs is. A value not available SHALL be `None`, and a limit of another kind or none `0`. `session_limit_range` SHALL be `None` while a limit in the other unit is in force. `session_limit_kind` SHALL be `soc` or `range` for these limits.

#### Scenario: Limit at eighty percent
- **WHEN** a limit of 80 % is in force and the state of charge is 62.4 %
- **THEN** `session_limit_kind` is `soc`, `session_limit_soc_pct` 80, `vehicle_soc_pct` 62, `session_limit_wh` 0

#### Scenario: Car silent
- **WHEN** the state of charge has not arrived for 86401 s
- **THEN** `vehicle_soc_pct` publishes `None`

#### Scenario: Nothing set
- **WHEN** no vehicle source is set
- **THEN** none of these topics is published

#### Scenario: An HTTP value is published
- **WHEN** MQTT is connected, SOC uses HTTP and Nova accepts a report of 62 %
- **THEN** `vehicle_soc_pct` publishes 62 under the usual timing rules without a subscription for SOC

### Requirement: Topics of the access by badge
Nova SHALL publish `rfid` and `remote_start` only while a badge is required, with the values of the HTTP state document: `rfid` its code, `remote_start` `ON` or `OFF`. No topic SHALL hold a badge number or name.

#### Scenario: Start without a badge allowed
- **WHEN** a badge is required, the installer allowed a remote start and a connected car waits for a badge
- **THEN** `rfid` publishes `waiting` and `remote_start` publishes `ON`

#### Scenario: Reader failed
- **WHEN** a badge is required, no permission is given and the reader does not answer
- **THEN** `rfid` publishes `reader_error`

#### Scenario: Free access
- **WHEN** no badge is required
- **THEN** neither topic is published

### Requirement: Only selected topics feed the shared readings
Nova SHALL subscribe for an input only if its source is MQTT. A late live or retained message from an earlier configuration SHALL NOT replace a reading, renew its age or count for recovery. HTTP acceptance SHALL NOT change MQTT packet counters. Broker disconnect or reconnect alone SHALL have no effect on HTTP inputs.

#### Scenario: Retained packet from the former source
- **WHEN** a queued retained power limit of 9000 W from the previous subscription arrives after switching to HTTP and accepting 4000 W
- **THEN** the limit remains 4000 W with its original receipt time

#### Scenario: No broker for one source
- **WHEN** the broker goes offline while HTTP grid power reports continue
- **THEN** Nova keeps processing the reports and only the silent inputs age out under their existing rules

### Requirement: The overrun signal payload is on or off
Nova SHALL subscribe at QoS 0 to the overrun signal topic when it is set. After optional ASCII whitespace at both ends, `on`, `true` and `1` SHALL read as on, `off`, `false` and `0` as off, in any letter case. The reading SHALL be 1000 thousandths for on and 0 for off. Any other payload SHALL give the error `too_long` above 32 bytes, else `not_a_number`. The parser SHALL never panic.

#### Scenario: Home Assistant states
- **WHEN** the payloads `ON`, `off`, `True`, `0` and ` 1` with a line feed arrive in turn on the overrun signal topic
- **THEN** the readings are on, off, on, off and on

#### Scenario: Neither on nor off
- **WHEN** the payloads `unavailable`, `2`, `1.0`, an empty payload and `{"state":"ON"}` arrive on the overrun signal topic
- **THEN** each gives the error `not_a_number`, and the signal is not on

#### Scenario: Arbitrary bytes
- **WHEN** any byte sequence of length 0 to 1024 is read as an overrun signal
- **THEN** the parser returns a value or an error and never panics
