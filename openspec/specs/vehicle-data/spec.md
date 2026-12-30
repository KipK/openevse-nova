# vehicle-data Specification

## Purpose

Defines the values of the car that Nova reads over MQTT: state of charge, range, remaining charge time and the car's own charge limit. It says when each is available, and that losing one never stops a charge.

## Requirements

### Requirement: Four optional vehicle inputs
Nova SHALL read the state of charge in %, the range in km or in miles, the remaining charge time in s and the car's own charge limit in %, each from a raw MQTT number parsed like a measurement or an HTTP report. Each input SHALL be optional and independent of the others. The unit of the range SHALL be the one chosen for that input, and Nova SHALL convert none.

#### Scenario: State of charge only
- **WHEN** only the state of charge topic is set and `62.4` arrives on it
- **THEN** the state of charge is 62 %, and no other vehicle value is shown anywhere

#### Scenario: Range in miles
- **WHEN** the unit is miles and `187.5` arrives on the range topic
- **THEN** the range is 187 mi in every client

#### Scenario: No topic
- **WHEN** no vehicle source is set
- **THEN** no vehicle value, no vehicle limit and no vehicle entity is offered

### Requirement: A vehicle value is available for 24 hours
A vehicle value SHALL be available while its latest accepted reading is a number in range and was received at most 86400 s ago. The ranges SHALL be 0 to 100 % for the state of charge and the car's limit, 0 to 2000 km or mi for the range, and 0 to 604800 s for the remaining time. An MQTT payload error, invalid MQTT value or accepted HTTP null SHALL make the value unavailable at once. Unplugging SHALL make no value unavailable.

#### Scenario: Sleeping car
- **WHEN** the last state of charge, `62`, arrived 20 h ago
- **THEN** it is available

#### Scenario: Too old
- **WHEN** no message has arrived for 86401 s
- **THEN** the state of charge is not available

#### Scenario: Source gone
- **WHEN** `62` and then `unavailable`, an empty payload or `140` arrives on the state of charge topic
- **THEN** the state of charge is not available

#### Scenario: Restart or new settings
- **WHEN** Nova restarts, or MQTT, measurement or vehicle settings are stored
- **THEN** no vehicle value is available until a message arrives

#### Scenario: Car plugged in again
- **WHEN** the state of charge is available, the car is unplugged and plugged in again
- **THEN** it is still available

#### Scenario: An HTTP sender loses SOC
- **WHEN** a limit of 80 % is counting, the car reports 62 % by HTTP then sends `{"soc_pct":null}`
- **THEN** the SOC becomes unavailable, the charge continues and the limit stays in force

#### Scenario: Range reports alone
- **WHEN** an HTTP SOC was last accepted 86401 s ago and range reports continue
- **THEN** the SOC is unavailable and the range retains its own age

### Requirement: Vehicle settings leave the measurements alone
A store of the vehicle settings SHALL make every vehicle value unavailable until a new message, and SHALL change no measurement reading, no received power limit, no voltage, and nothing that load shedding or solar charging worked out from them.

#### Scenario: Stored during a charge with load shedding
- **WHEN** load shedding holds a charge at 10 A, meter values arrive every second, and the installer stores another range topic
- **THEN** the store changes no permitted current, the meter readings and the received power limit stay, and load shedding falls back only if the next meter value is later than its refresh delay

#### Scenario: Message of the earlier session
- **WHEN** a message of the session that ends arrives after the store
- **THEN** it changes no value and no command of that session is applied

### Requirement: Retained vehicle values are shown
A retained message on a vehicle topic SHALL give its value, whatever the "use retained values" option, and SHALL be marked retained. It SHALL NOT replace a live value of the same MQTT session, nor give a remaining charge time.

#### Scenario: Value kept by the broker
- **WHEN** "use retained values" is off and the state of charge topic holds a retained `62` when Nova subscribes
- **THEN** the state of charge is 62 %, marked retained

#### Scenario: Retained after live
- **WHEN** a retained `50` arrives after a live `62` of the same session
- **THEN** the state of charge stays 62 %

### Requirement: The remaining charge time counts down
The remaining charge time SHALL be available only while a charge runs and from a live message received since the charge last started. It SHALL be the received value less the time since its reception, and SHALL stop being available when that reaches 0.

#### Scenario: Two minutes later
- **WHEN** `3600` arrives during a charge and nothing follows for 120 s
- **THEN** the remaining time is 3480 s

#### Scenario: Charge paused
- **WHEN** the charge is paused, then resumes without a new message
- **THEN** no remaining time is available

### Requirement: Losing a vehicle value never acts on the charge
No missing, late, unreadable or out-of-range vehicle value SHALL pause a charge, change a current or a mode, remove a session limit, or ask the user anything. A vehicle value SHALL act on the charge only by reaching a session limit.

#### Scenario: Source silent during a charge
- **WHEN** a charge runs with a limit of 80 %, the state of charge is 60 %, and no message arrives any more
- **THEN** the charge goes on, and the limit stays in force

#### Scenario: Broker lost
- **WHEN** the MQTT session is lost during a charge with a limit of 80 % and load shedding off
- **THEN** the charge goes on at the same current

### Requirement: Vehicle time boundaries apply to HTTP
An HTTP report SHALL count as live at its receipt time for the plug-in, remaining-time and session-limit rules. Eligibility SHALL require a live number strictly after the turn that detected plug-in, ignoring repeats of the pre-plug value until a different one arrives. A remaining time SHALL require a live update since the last start and count down only while charging.

#### Scenario: Value from before plug-in
- **WHEN** a car is connected after an HTTP report of 85 % and a limit of 80 % is set using the still available SOC
- **THEN** neither the old value nor an immediate repeat of 85 % can reach the limit. A subsequent live 40 % followed by a live 80 % reaches it

#### Scenario: Resume without a report
- **WHEN** a car reports 3600 s during a charge, then the charge pauses and resumes
- **THEN** no remaining time is available until another report for the new charge arrives
