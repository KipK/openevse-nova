# local-api Delta Specification

## MODIFIED Requirements

### Requirement: Installer measurements resource reports topics and readings
With an installer session, `GET /api/v1/installer/measurements` SHALL return `http_inputs`, the topic of each measurement (empty when not set), `use_retained`, `mqtt_state` (the connection state of the MQTT resource) and, in `readings`, per measurement the latest reading (`value_milli` or `error`, with `age_ms` and `retained`), or null when nothing arrived since the start or the last change of the MQTT settings. Without an installer session the request SHALL be refused.

#### Scenario: Reading shown with its age
- **WHEN** the L1 reading is 12000, received 3000 ms ago from a live message
- **THEN** the readings hold, for L1, `value_milli` 12000, `age_ms` 3000 and `retained` false

#### Scenario: Retained reading marked
- **WHEN** the L1 reading was stored from a retained message 3000 ms ago
- **THEN** the readings hold, for L1, `retained` true and `age_ms` 3000, and `use_retained` is true

#### Scenario: Dynamic power limit reading
- **WHEN** the dynamic power limit reading is a retained 4000000, received 5000 ms ago
- **THEN** the readings hold, for the dynamic power limit, `value_milli` 4000000, `age_ms` 5000 and `retained` true

#### Scenario: Measurements during an upload
- **WHEN** an installer session reads the measurements while a firmware upload runs, 20000 ms after the last L1 message
- **THEN** `mqtt_state` is `yielded` and the L1 reading has an `age_ms` of at least 20000

#### Scenario: Measurements without an installer session
- **WHEN** a client without an installer session reads or writes the measurements resource
- **THEN** the request is refused like the other installer routes, no topic is returned and nothing is stored

### Requirement: Installer measurements resource stores topics
With an installer session, `PUT /api/v1/installer/measurements` SHALL validate and store `http_inputs`, the topics and `use_retained` in one write, apply them without a restart, and answer the resource as stored. An empty topic SHALL clear it. An absent dynamic power limit topic SHALL keep the stored one, and an absent `use_retained` SHALL store false.

#### Scenario: Topic stored
- **WHEN** an installer session PUTs a new grid power topic
- **THEN** the response is 200 with that topic and every reading null, and the MQTT connection settings are unchanged

#### Scenario: Invalid topic
- **WHEN** an installer session PUTs an L1 topic containing `#`
- **THEN** the response is 422 `invalid_field` naming `grid_current_l1_topic`, and nothing is stored

#### Scenario: Topic omitted in a PUT
- **WHEN** a dynamic power limit topic is stored and an installer session PUTs measurements without that field
- **THEN** the stored dynamic power limit topic is unchanged, so a client that does not know the field never lifts a lowered limit

#### Scenario: Retained option omitted
- **WHEN** `use_retained` is stored true and an installer session PUTs measurements without a `use_retained` field
- **THEN** `use_retained` is stored false

#### Scenario: Measurements before the image mark
- **WHEN** an installer session PUTs measurements before the running image is marked valid
- **THEN** the response is 409 `image_not_confirmed` and nothing is stored

#### Scenario: Write failed
- **WHEN** the write of the settings fails
- **THEN** the response is the storage error, and the running topics and readings are unchanged

### Requirement: State reports the vehicle values
The state SHALL carry `vehicle`: `null` without a vehicle source, otherwise an object with a member per configured source, `soc_pct`, `range_km` or `range_mi`, `charge_time_left_s`, `charge_limit_pct`, each a whole number rounded down or `null` when not available. `soc_age_s` and `range_age_s` SHALL come with the first two, `null` when the value is retained or not available.

#### Scenario: Two topics
- **WHEN** the state of charge and range topics are set in km, `62.4` arrived 30 s ago and nothing arrived on the range
- **THEN** the state holds {"soc_pct": 62, "range_km": null, "soc_age_s": 30, "range_age_s": null}

#### Scenario: No topic
- **WHEN** no vehicle source is set
- **THEN** `vehicle` is `null`

#### Scenario: Value lost
- **WHEN** the state of charge stops being available
- **THEN** every stream client receives, within 1000 ms, a state where `soc_pct` is `null`

#### Scenario: An HTTP source with MQTT off
- **WHEN** only SOC is configured by HTTP, no value has arrived and MQTT is off
- **THEN** the state and WebSocket both carry `{"soc_pct":null,"soc_age_s":null}` in `vehicle`

### Requirement: Installer vehicle resource
With an installer session, `GET /api/v1/installer/vehicle` SHALL return `http_inputs`, the four topics (empty when not set), `range_unit` (`km` or `mi`), `mqtt_state`, `readings` as in `installer/measurements`, and in `refused` the topics that the broker refused in this session. `PUT` SHALL validate and store `http_inputs`, the topics and the unit in one write, apply them without a restart, and answer the resource as stored. Without an installer session both SHALL be refused.

#### Scenario: Topics stored
- **WHEN** an installer puts a state of charge topic and the unit `mi`
- **THEN** the response holds them, Nova subscribes to the topic within 10 s, and they survive a restart

#### Scenario: Unreadable value
- **WHEN** `unavailable` arrives on the state of charge topic and the installer reads the resource
- **THEN** its reading holds the error `not_a_number` and its age

#### Scenario: Without a session
- **WHEN** a client without an installer session reads or stores the resource
- **THEN** it is refused, no topic is shown and nothing is stored

#### Scenario: Topic not valid
- **WHEN** an installer puts `car/#` as the range topic
- **THEN** the response is 422 `invalid_field` naming `range_topic`, and nothing is stored

#### Scenario: Refused by the broker
- **WHEN** the broker refuses the range topic
- **THEN** `refused` holds `range_topic` until the session ends, and `mqtt_state` is `connected`

#### Scenario: Too early or busy
- **WHEN** an installer puts topics before the running image is marked valid, or while an MQTT or vehicle store is under way
- **THEN** the response is 409 `image_not_confirmed`, or 503 `busy`, and nothing is stored

#### Scenario: Write failed
- **WHEN** the write fails
- **THEN** the response is 503 `storage_error`, and the topics and values in force are unchanged

## ADDED Requirements

### Requirement: Source selection in installer resources
On installer measurements and vehicle resources, `http_inputs` SHALL list the keys of `readings` supplied over HTTP, in the order of the resource. A PUT replaces that set when present, preserving it when omitted. The list SHALL contain unique reading names of that resource only. Each listed key SHALL have an empty topic. Any other key uses its nonempty MQTT topic or has no source. Selection SHALL work before a token is issued. No automatic failover is permitted.

#### Scenario: Different sources
- **WHEN** `http_inputs` contains `grid_power` and `grid_current_l1`, both topics are empty and the voltage topic is `meter/v`
- **THEN** both measurements accept HTTP, voltage accepts only MQTT and other empty rows are disabled

#### Scenario: Existing client
- **WHEN** a client omits `http_inputs` and leaves the topic of a selected HTTP input empty
- **THEN** that input remains on HTTP, including when its optional topic field is omitted

#### Scenario: Move to MQTT
- **WHEN** a vehicle PUT replaces `["soc"]` with `[]` and sets `soc_topic` to `car/battery`
- **THEN** the old SOC disappears and only the new topic can supply SOC

#### Scenario: Invalid list
- **WHEN** a client supplies an unknown or duplicate name, or a nonempty topic for a selected HTTP quantity after merging omitted fields
- **THEN** Nova answers 422 `invalid_field` naming `http_inputs` and leaves all settings and readings untouched

### Requirement: Diagnostics identify the source
Both resources SHALL report the latest HTTP sample using the existing `value_milli` or `error`, `age_ms` and `retained:false` shape. A report of null SHALL appear as the error `unavailable`. The reading itself SHALL be null before any report. Connection status and subscription refusals SHALL refer only to MQTT.

#### Scenario: No broker
- **WHEN** battery power comes by HTTP and the broker is disabled
- **THEN** the latest battery value and age are present, `mqtt_state` is `disabled` and there is no subscription failure for this quantity

### Requirement: Installer token management
GET /api/v1/installer/input-token SHALL return only `{"configured":true}` or `{"configured":false}`. POST to that path with `action` equal to `issue` or `revoke` and `current_pin` SHALL replace any token or remove it. Issue returns 200 with only `token` as 64 lower-case hex digits. Revocation returns 200 with `{"configured":false}`, including when absent. Access protection and PIN error precedence apply.

#### Scenario: Busy or failed write
- **WHEN** another mutation owns the writer or persistence fails with the previous record intact
- **THEN** the response is respectively 503 `busy` or 503 `storage_error`, no secret is returned and the previous token status holds; after a failed revocation the token is refused all the same until the next restart

#### Scenario: Forgotten token
- **WHEN** the installer issues a second token then checks status
- **THEN** the new secret appears only in the POST result and the GET reports only `configured` true
