# Spec Delta

## MODIFIED Requirements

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

### Requirement: MQTT never acts on the charger
Messages received over MQTT SHALL only update the readings and the MQTT status. The MQTT client SHALL NOT send RAPI frames, queue commands, or change a cap, a gate, a mode or a setting. Only the control turn SHALL act on the readings, by the rules of `grid-measurement`, `rapi-link`, `load-shedding` and `solar-divert`.

#### Scenario: Message on a measurement topic during a charge
- **WHEN** load shedding is disabled, a charge runs in mode Normal and measurement messages arrive on topics other than the voltage
- **THEN** the RAPI frames sent are those of the polling and control schedule alone, and the charge current is unchanged
