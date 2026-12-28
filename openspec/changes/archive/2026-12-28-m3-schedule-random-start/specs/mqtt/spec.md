## MODIFIED Requirements

### Requirement: Topics of the options
Nova SHALL publish `solar_state`, `solar_reason`, `solar_hold_left_s`, `solar_current_ma`, `solar_power_w` and `battery_power_w` only while solar charging is on; `shedding_state`, `shedding_reason`, `shedding_current_ma` and `shedding_power_limit_w` only while load shedding is on; `grid_power_w` while either is on; and `schedule_in_slot`, `schedule_goal_reached`, `schedule_goal_wh`, `schedule_next_change_s` and `schedule_slots` only while the schedule is on.

#### Scenario: Options off
- **WHEN** the three options are off
- **THEN** none of these topics is published

#### Scenario: Next slot
- **WHEN** the schedule is on, no slot runs, and the next one starts in 2 h
- **THEN** `schedule_in_slot` publishes `OFF` and `schedule_next_change_s` publishes `7200`

#### Scenario: Random delay of a start
- **WHEN** it is 22:05 in a slot from 22:00 whose start is delayed to 22:17
- **THEN** `schedule_in_slot` publishes `OFF` and `schedule_next_change_s` publishes `720`
