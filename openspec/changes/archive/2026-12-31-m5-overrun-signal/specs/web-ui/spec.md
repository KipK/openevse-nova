# Spec Delta

## ADDED Requirements

### Requirement: The Measurements page sets the overrun signal
The Measurements section SHALL offer a row "Limit exceeded signal" with its source, its latest value as Yes or No with its age, that it is optional and can only lower the current, and what the chosen source must send: ON or OFF over MQTT, true, false or null over HTTP. While the row has a source, it SHALL offer the overrun delay from 10 to 60 s with a slider, and say that charging drops to 6 A after it, and pauses without recent meter values.

#### Scenario: No signal
- **WHEN** no signal source is stored
- **THEN** the row is folded with the other optional measurements, and no delay is shown

#### Scenario: Signal chosen
- **WHEN** the installer chooses a source for the signal
- **THEN** the delay is shown at 15 s, and one save stores the source and the delay with the other measurements

#### Scenario: Signal over HTTP
- **WHEN** the installer chooses HTTP for the signal
- **THEN** the row shows the address, the field `grid_overrun` and the values true, false and null

#### Scenario: Signal stuck
- **WHEN** the last message said on 14 minutes ago
- **THEN** the row says Yes (Oui in French), 14 minutes ago

#### Scenario: Payload not understood
- **WHEN** the latest reading of the signal is the error `not_a_number`
- **THEN** the row says that the value cannot be read, and speaks of no number

### Requirement: Help of the overrun signal
The help of the overrun signal SHALL say in English and French how to choose the delay, that a charge at 6 A pauses only without recent meter values, and then until the signal ends, that the limit of the signal and the limit set in Nova should be the same, and that the signal is sent with every meter message, on and off alike, never by a timer that repeats the last state.

#### Scenario: Help opened
- **WHEN** the installer opens the "?" of the row
- **THEN** each of these four points is in the text, in the language of the page

### Requirement: The Load shedding section names the overrun signal
While the state gives the reason `overrun_signal`, the Load shedding section SHALL name the limit exceeded signal as the cause, in place of the state of the meter values, beside the cap in force and, during a pause that nothing else holds, say that charging resumes by itself.

#### Scenario: Charge held at 6 A
- **WHEN** `shedding.state` is `active`, `shedding.reason` is `overrun_signal` and the shedding cap is 6000 mA
- **THEN** the section names the limit exceeded signal and shows 6 A

#### Scenario: Paused by the signal without meter values
- **WHEN** `shedding.state` is `fallback`, `shedding.fallback` is `min`, `shedding.reason` is `overrun_signal` and the shedding cap is 0 mA
- **THEN** the section names the limit exceeded signal as the cause, says that charging resumes by itself, and does not say that it waits for new meter values

## MODIFIED Requirements

### Requirement: The Charge screen names load shedding
When load shedding binds or pauses the charge, the banner SHALL name load shedding and, in fallback or for the overrun signal, the reason in plain words, instead of "below minimum current", and the details view SHALL list the load shedding cap.

#### Scenario: Limited by shedding
- **WHEN** `binding` is `load_shedding` at 11000 mA and `shedding.reason` is null
- **THEN** the banner says the current is reduced to protect the house supply, and the details list load shedding 11 A

#### Scenario: Paused for lack of room
- **WHEN** `binding` is `load_shedding` at 4000 mA, `shedding.state` is `active` and `shedding.reason` is null
- **THEN** the banner says charging is paused because the house uses too much, and that it resumes by itself

#### Scenario: Paused in the 6 A fallback
- **WHEN** `shedding.fallback` is `min`, `binding` is `load_shedding` below 6000 mA and `shedding.reason` is not `overrun_signal`
- **THEN** the banner says that the last meter values left no room for the car and that charging waits for new ones

#### Scenario: Paused by the fallback
- **WHEN** `binding` is `load_shedding` at 0 mA and `shedding.reason` is `input_stale`
- **THEN** the banner says charging is paused because the meter has not sent a recent value

#### Scenario: Reduced or paused by the overrun signal
- **WHEN** `binding` is `load_shedding`, `shedding.reason` is `overrun_signal`, and the cap is 6000 mA, then 0 mA, in `active` or in the fallback `min`, and nothing else holds the charge
- **THEN** the banner names the limit exceeded signal, with the current for the first, and says for the second that charging is paused and resumes by itself

#### Scenario: Paused by the overrun signal before a start
- **WHEN** the overrun signal pauses the charge and `closed_gates` holds `manual_start`
- **THEN** the banner names the limit exceeded signal and promises no resume, and Start is offered
