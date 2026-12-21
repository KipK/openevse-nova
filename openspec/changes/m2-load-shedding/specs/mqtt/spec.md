# Spec Delta

## MODIFIED Requirements

### Requirement: Measurement payloads are raw numbers
Nova SHALL subscribe at QoS 0 to each configured measurement topic: grid power, grid current on L1, L2 and L3, grid voltage, and the dynamic power limit. It SHALL parse each payload as a raw decimal number: optional ASCII whitespace (space, tab, CR, LF), an optional sign, digits, an optional fraction, then optional whitespace. The value SHALL be in thousandths of the unit, with extra decimals truncated toward zero, and the parse SHALL use no floating point.

#### Scenario: Integer current
- **WHEN** the payload `12` arrives on the grid current L1 topic
- **THEN** the L1 reading is 12000

#### Scenario: Negative power with decimals
- **WHEN** the payload ` -1234.5678 ` arrives on the grid power topic
- **THEN** the grid power reading is -1234567

#### Scenario: Dynamic power limit
- **WHEN** the payload `6000` arrives on the dynamic power limit topic
- **THEN** the dynamic power limit reading is 6000000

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

### Requirement: Each quantity keeps only its latest reading, in RAM
For each quantity Nova SHALL keep only the latest reading in RAM, with its value or its error, its monotonic receive time and whether a retained message stored it, readable from either core. An error SHALL replace the earlier value. A reading's receive time SHALL never be earlier than the previous one's. Nothing received over MQTT SHALL be written to flash.

#### Scenario: Error after a value
- **WHEN** `12` and then `unknown` arrive on the L1 topic
- **THEN** the L1 reading is the error `not_a_number`, and 12000 is no longer reported as the latest

#### Scenario: Restart
- **WHEN** Nova restarts
- **THEN** every reading is empty until a new message arrives

#### Scenario: Ten minutes of readings
- **WHEN** the six measurement topics receive one message per second for 10 minutes
- **THEN** no record store runs and the `nvs` erase count is unchanged

### Requirement: MQTT never acts on the charger
Messages received over MQTT SHALL only update the readings and the MQTT status. The MQTT client SHALL NOT send RAPI frames, queue commands, or change a cap, a gate, a mode or a setting. Only the control turn SHALL act on the readings, by the rules of `grid-measurement`, `rapi-link` and `load-shedding`.

#### Scenario: Message on a measurement topic during a charge
- **WHEN** load shedding is disabled, a charge runs and measurement messages arrive on topics other than the voltage
- **THEN** the RAPI frames sent are those of the polling and control schedule alone, and the charge current is unchanged
