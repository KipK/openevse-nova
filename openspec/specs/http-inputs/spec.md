# http-inputs Specification

## Purpose

Defines how a local sender supplies electrical and vehicle readings to Nova over HTTP, including partial updates and explicit loss of a source.

## Requirements

### Requirement: Partial reports
Nova SHALL accept a nonempty JSON object on POST /api/v1/inputs/measurements or POST /api/v1/inputs/vehicle with the input token. Each allowed member takes a JSON number or null, and `grid_overrun` true, false or null. An omitted member SHALL keep its value, error and receive time. The 200 response `{"accepted":true}` confirms that the batch is in RAM. Control evaluates the latest readings on its own turn.

#### Scenario: An independent feed
- **WHEN** a sender posts `{"grid_power_w":-2300}` 12 s after a report of L1 current
- **THEN** the power is 2300 W exported and L1 is still 12 s old

#### Scenario: Two values in one report
- **WHEN** a sender posts `{"soc_pct":62,"range_km":285}` with both inputs configured for HTTP in km
- **THEN** the response is 200 and both readings have the same receive time

### Requirement: Same units and decimals as MQTT
A number SHALL be in the unit of the MQTT topic of the same quantity, with or without decimals. It SHALL be kept in thousandths, with extra decimals truncated toward zero, without floating point.

#### Scenario: Same value over both transports
- **WHEN** `-1234.5678` is sent as `grid_power_w` over HTTP, or arrives on the grid power topic over MQTT
- **THEN** the grid power reading is -1234567 thousandths in both cases

### Requirement: Electrical quantities
The measurements route SHALL accept `grid_power_w` (positive import), `battery_power_w` (positive discharge) and `solar_power_w` (power for the car), each −500000 to 500000 W, signed `grid_current_l1_a`, `grid_current_l2_a` and `grid_current_l3_a` each −1000 to 1000 A, `grid_voltage_v` 80 to 480 V and `grid_power_limit_w` 0 to 500000 W. All bounds are inclusive.

#### Scenario: Units in diagnostics
- **WHEN** the report is `{"grid_current_l2_a":-12.5,"grid_voltage_v":231.4,"battery_power_w":-800}`
- **THEN** the raw values in thousandths are respectively -12500, 231400 and -800000 with retained false

#### Scenario: Milliamperes by mistake
- **WHEN** a sender posts `{"grid_current_l1_a":12500}`
- **THEN** the response is 422 naming `grid_current_l1_a` and the reading is unchanged

#### Scenario: Zero limit
- **WHEN** a report sets the dynamic limit to 0 W
- **THEN** it is a valid zero limit and remains distinct from a missing limit

### Requirement: Vehicle quantities
The vehicle route SHALL accept `soc_pct` and `charge_limit_pct` from 0 to 100 %, `charge_time_left_s` from 0 to 604800 s and either `range_km` or `range_mi` from 0 to 2000 in the configured unit, inclusive. Both range keys together, even null, SHALL give 400 `invalid_body`. A single wrong unit SHALL give 422 `invalid_field` naming the key. Nova SHALL perform no distance conversion.

#### Scenario: Wrong unit
- **WHEN** the unit is mi and the report is `{"soc_pct":65,"range_km":280}`
- **THEN** the response is 422 naming `range_km` and neither reading changes

#### Scenario: Display limit
- **WHEN** the car reports `{"charge_limit_pct":85,"charge_time_left_s":3600}` during a charge
- **THEN** the car limit is displayed, the countdown starts and no session limit is set

### Requirement: Strict atomic validation
After the normal HTTP guards and token check, Nova SHALL reject an empty object, duplicate or unknown key, wrong type, number with an exponent or number over 32 characters with 400 `invalid_body`. A value outside its bounds, however large, or a field whose source is not HTTP SHALL give 422 `invalid_field` naming the field. A refused batch SHALL change no reading, age or recovery count.

#### Scenario: Wrong source even for null
- **WHEN** grid power uses HTTP, voltage uses MQTT and a report includes both with voltage null
- **THEN** the response is 422 naming `grid_voltage_v` and neither reading changes

#### Scenario: No freshness extension
- **WHEN** a batch contains a valid power and 480.001 V, or includes a client timestamp, or repeats a key
- **THEN** the responses are respectively 422, 400 and 400 and the old power continues to age

#### Scenario: HTTP limits
- **WHEN** a client sends a rejected Origin, a 1025-byte JSON body or a text/plain body separately
- **THEN** the respective statuses are 403, 413 and 415 and no value is accepted

### Requirement: Explicit unavailability
A null SHALL store a new non-retained error `unavailable` at receipt. If still latest at the control turn it SHALL end validity for powers, currents and vehicle values under their existing error rules. It SHALL leave the last usable voltage and dynamic power limit in force. A rejected request SHALL never act as a null.

#### Scenario: Lost grid feed
- **WHEN** `{"grid_power_w":null}` is accepted while shedding requires grid power and is still latest at the next turn
- **THEN** diagnostics show `unavailable`, fallback applies within 1000 ms and recovery requires two spaced live readings

#### Scenario: Current limit only
- **WHEN** only a per-phase current limit is set, all required currents stay live and the optional grid power is reported null
- **THEN** the power reading shows an error but shedding stays active on the current inputs

#### Scenario: Last usable values
- **WHEN** voltage was 236400 mV and the dynamic limit was 4000 W and both are reported null
- **THEN** the raw readings show errors and the effective values stay 236400 mV and 4000 W without renewing the last usable voltage time

### Requirement: Receipt and ordering
Nova SHALL commit a validated batch once with a single local monotonic receive time, in commit order, without a queue. Readers SHALL see the whole batch or none. Each accepted repeat renews its fields, subject to the vehicle session rules. A token retired before commit SHALL give 401. Settings stored since the request began SHALL give 409 `inputs_changed`: those of its own group, and for the vehicle the MQTT and measurement settings too. A report during a factory reset SHALL give 503 `busy`.

#### Scenario: Source switch
- **WHEN** an admitted report races a completed change from HTTP to MQTT and back before its commit
- **THEN** it receives 409 and cannot restore a value of the previous configuration

#### Scenario: Vehicle settings stored during a meter report
- **WHEN** the vehicle settings are stored while the body of a measurements report arrives
- **THEN** the report is accepted with 200

#### Scenario: Restart requested
- **WHEN** a restart is requested and waits for its writes, and a meter report arrives
- **THEN** it is accepted, so that the meter does not become stale before the restart

#### Scenario: Lost answer
- **WHEN** the connection breaks after commit but before the client receives 200
- **THEN** the batch stays visible, with no deferred retry by Nova

### Requirement: Without a power limit over HTTP the configured one applies
A dynamic power limit received over HTTP SHALL stay in force without being repeated. It SHALL be absent after a restart and after a store of the MQTT or measurement settings, until it is reported again. Meanwhile the configured power limit SHALL apply. Nova SHALL NOT store the received limit.

#### Scenario: Sent once
- **WHEN** the configured limit is 9000 W and a limit of 4000 W was reported once, ten hours ago
- **THEN** the effective limit is still 4000 W

#### Scenario: Restart under a lowered limit
- **WHEN** the configured limit is 9000 W, an HTTP limit of 4000 W is in force and Nova restarts
- **THEN** the effective limit is 9000 W until the next report, and 4000 W from the first control turn after a report of 4000 W

#### Scenario: Another broker address
- **WHEN** an HTTP limit of 4000 W is in force and the installer stores another broker host
- **THEN** the limit is absent until the next report, as after a restart

### Requirement: A sender never holds a connection
Nova SHALL close the connection after its answer to an input report, so that senders leave the connections of the commands free.

#### Scenario: Fast senders
- **WHEN** four event streams are open and two senders report every 500 ms with keep-alive
- **THEN** each answer closes its connection and a pause command is answered

### Requirement: Volatile ingestion
An input report SHALL update only the shared readings. It SHALL never enqueue a command, send a controller frame, write configuration or persist a sample. Normal control, energy accounting and session-limit persistence SHALL continue independently.

#### Scenario: Sustained feed
- **WHEN** a meter reports every second for 60 s on an idle unit
- **THEN** no flash write is attributable to ingestion and a restart leaves all readings empty

### Requirement: The overrun signal over HTTP
The measurements route SHALL accept `grid_overrun`: true for on, false for off, null for a signal that the sender lost. It SHALL follow the rules of the other members: its source must be HTTP, and a refused report changes nothing. A number or a text SHALL give 400 `invalid_body`.

#### Scenario: Signal with a reading
- **WHEN** a sender posts `{"grid_overrun":true,"grid_power_w":9400}` with both inputs configured for HTTP
- **THEN** the response is 200, the signal is on and both readings have the same receive time

#### Scenario: Text instead of a boolean
- **WHEN** a sender posts `{"grid_overrun":"on"}` or `{"grid_overrun":1}`
- **THEN** the response is 400 `invalid_body` and the signal is unchanged

#### Scenario: Refused field beside the signal
- **WHEN** a sender posts `{"grid_overrun":true,"grid_power_w":"high"}` with both inputs configured for HTTP
- **THEN** the response is 400 `invalid_body` and the signal is unchanged

#### Scenario: Signal over MQTT
- **WHEN** the overrun signal uses MQTT and a sender posts `{"grid_overrun":true}`
- **THEN** the response is 422 `invalid_field` naming `grid_overrun` and the signal is unchanged
