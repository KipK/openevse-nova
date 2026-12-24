# mqtt Specification

## Purpose

Defines Nova's MQTT transport. Nova connects to a broker and keeps the connection. It receives one raw number per measurement topic and hands it onward through a volatile interface. It publishes a minimal state and its availability. It does this without sending RAPI, without writing flash and without taking the heap below its floor.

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
Nova SHALL connect with a last will of `offline` on `<base>/availability`, retained, and SHALL publish `online` there, retained, once connected. A settings change SHALL end the session with a normal disconnect, without the will, after publishing `offline` there, retained, on the base topic of the session that ends; a factory reset SHALL do the same when a session is up, on a best effort within one second.

#### Scenario: Nova loses power
- **WHEN** Nova loses power while connected
- **THEN** the broker publishes `offline` on `<base>/availability` within 60 s

#### Scenario: Disabled while connected
- **WHEN** MQTT is disabled, or the broker or base topic changes, while connected
- **THEN** `offline` is published, retained, on `<old base>/availability` within one second, the session ends with a normal disconnect, and no will is sent

#### Scenario: Connected
- **WHEN** Nova connects
- **THEN** `<base>/availability` holds `online`, retained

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
For each quantity Nova SHALL keep only the latest reading in RAM, with its value or its error, its monotonic receive time and whether a retained message stored it, readable from either core. An error SHALL replace the earlier value. A reading's receive time SHALL never be earlier than the previous one's. Nothing received over MQTT SHALL be written to flash.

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
With "use retained values" off, a measurement message delivered with the retain flag SHALL be dropped and counted, and SHALL NOT change the reading. With it on, it SHALL update the reading, marked retained; only a live message SHALL clear the mark. In a session, a retained message SHALL NOT replace a reading stored by a live message of that session. A retained message on the dynamic power limit topic SHALL update its reading, marked retained, whatever the option.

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

### Requirement: Nova publishes a minimal state at a bounded rate
While connected, Nova SHALL publish under `<base>/`:
- `status`, the state's status kind, retained;
- `current_ma`, `power_w`, `session_wh` and `total_wh`, as decimal integers, not retained, all at QoS 0.

A topic SHALL be published when its value changes, at most once per 5000 ms, and again 60000 ms after its last publication. A null or stale value SHALL NOT be published. Publication SHALL write nothing to flash.

#### Scenario: Fast-changing current
- **WHEN** the measured current changes every second for 60 s
- **THEN** `current_ma` is published at most 12 times in that minute

#### Scenario: Stale snapshot
- **WHEN** the state's status is `unknown` because the snapshot is stale
- **THEN** `status` publishes `unknown` and the numeric topics are not published

### Requirement: MQTT never acts on the charger
Messages received over MQTT SHALL only update the readings and the MQTT status. The MQTT client SHALL NOT send RAPI frames, queue commands, or change a cap, a gate, a mode or a setting. Only the control turn SHALL act on the readings, by the rules of `grid-measurement`, `rapi-link`, `load-shedding` and `solar-divert`.

#### Scenario: Message on a measurement topic during a charge
- **WHEN** load shedding is disabled, a charge runs in mode Normal and measurement messages arrive on topics other than the voltage
- **THEN** the RAPI frames sent are those of the polling and control schedule alone, and the charge current is unchanged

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
