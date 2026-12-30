# vehicle-data Delta Specification

## RENAMED Requirements

- FROM: `### Requirement: Four optional vehicle topics`
- TO: `### Requirement: Four optional vehicle inputs`

## MODIFIED Requirements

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

## ADDED Requirements

### Requirement: Vehicle time boundaries apply to HTTP
An HTTP report SHALL count as live at its receipt time for the plug-in, remaining-time and session-limit rules. Eligibility SHALL require a live number strictly after the turn that detected plug-in, ignoring repeats of the pre-plug value until a different one arrives. A remaining time SHALL require a live update since the last start and count down only while charging.

#### Scenario: Value from before plug-in
- **WHEN** a car is connected after an HTTP report of 85 % and a limit of 80 % is set using the still available SOC
- **THEN** neither the old value nor an immediate repeat of 85 % can reach the limit. A subsequent live 40 % followed by a live 80 % reaches it

#### Scenario: Resume without a report
- **WHEN** a car reports 3600 s during a charge, then the charge pauses and resumes
- **THEN** no remaining time is available until another report for the new charge arrives
