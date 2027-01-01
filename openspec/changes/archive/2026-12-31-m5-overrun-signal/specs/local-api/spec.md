# Spec Delta

## ADDED Requirements

### Requirement: Measurements resource carries the overrun signal
The installer measurements resource SHALL have `grid_overrun_topic`, `grid_overrun_delay_s` and the reading `grid_overrun`, by the rules of the other topics and readings, with `value_milli` 1000 for on and 0 for off. `http_inputs` SHALL accept `grid_overrun`, listed last. A PUT without one of the two fields SHALL keep the stored value; an empty topic SHALL clear it. A delay below 10 or above 60 SHALL be refused with 422 naming the field and its bounds.

#### Scenario: Client that does not know them
- **WHEN** a signal topic and a delay of 20 s are stored and an installer session PUTs measurements without these fields
- **THEN** both are kept

#### Scenario: Signal over HTTP
- **WHEN** an installer session PUTs `http_inputs` with `grid_overrun` and an empty `grid_overrun_topic`
- **THEN** the resource lists `grid_overrun` in `http_inputs`, and a report can set it

#### Scenario: Delay out of range
- **WHEN** an installer session PUTs `grid_overrun_delay_s` 9 or 61
- **THEN** the answer is 422 `invalid_field` naming `grid_overrun_delay_s` with 10 and 60, and nothing is stored

#### Scenario: Nine topics
- **WHEN** nine topics of 52 characters are stored beside short connection texts
- **THEN** the PUT body and the resource fit their buffers, and the widest state document is not longer than before this input

## MODIFIED Requirements

### Requirement: State reports load shedding
The state SHALL include `shedding`: `state` (`off`, `active`, `fallback`), the `fallback` in force or null, the `reason` (`no_source`, `input_missing`, `input_stale`, `input_error`, `waiting_readings`, `settings_unreadable`, `overrun_signal`, or null), the effective `power_limit_w` or null, and per input needed its `status` (`missing`, `waiting`, `live`, `stale`, `error`), `value_milli`, `age_ms`, and `retained` true when a retained value lowers the cap. The cap SHALL be in `limits.caps` only.

#### Scenario: Active with a live meter
- **WHEN** shedding is enabled with a power limit, grid power is live at 3000 W received 2000 ms ago, and the cap is 25000 mA
- **THEN** `shedding.state` is `active`, `limits.caps.load_shedding` is 25000 and the grid power input is `live` with `value_milli` 3000000 and `age_ms` 2000

#### Scenario: Fallback after the feed stopped
- **WHEN** the grid power feed stopped 70000 ms ago with a 60 s refresh delay and the fallback `stop`
- **THEN** `shedding.state` is `fallback`, `fallback` is `stop`, `reason` is `input_stale`, the grid power input is `stale`, `limits.caps.load_shedding` is 0, `binding` is `load_shedding` and `closed_gates` contains `below_minimum`

#### Scenario: Shedding disabled
- **WHEN** shedding is disabled
- **THEN** `shedding.state` is `off` and `limits.caps.load_shedding` is null

#### Scenario: Contract carries the new names
- **WHEN** the host test suite renders a state with shedding in fallback and binding
- **THEN** it validates against `api/openapi.yaml` without a change of `api_version`

#### Scenario: Overrun signal on
- **WHEN** shedding is enabled, every needed input is live and the overrun signal is on
- **THEN** `shedding.state` is `active` and `reason` is `overrun_signal`, over HTTP, in the event stream and on the MQTT topic `shedding_reason`

#### Scenario: Wait after a pause by the overrun signal
- **WHEN** every needed input is live and the signal that paused the charge has gone off less than the rise filter time ago
- **THEN** `shedding.state` is `active`, `reason` is still `overrun_signal`, and it is null once the wait is over

#### Scenario: Overrun signal during a fallback
- **WHEN** the grid power input is stale, the fallback is `min` and the overrun signal is on
- **THEN** `shedding.state` is `fallback`, and `reason` is `input_stale` while the signal does not put the cap below the fallback, then `overrun_signal` from the pause until the signal's pause ends

#### Scenario: Overrun signal during the fallback stop
- **WHEN** the grid power input is stale, the fallback is `stop` and the overrun signal is on
- **THEN** `reason` is `input_stale`, because the fallback already pauses the charge
