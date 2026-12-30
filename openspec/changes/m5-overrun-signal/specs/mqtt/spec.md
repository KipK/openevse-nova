# Spec Delta

## ADDED Requirements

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

## MODIFIED Requirements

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
