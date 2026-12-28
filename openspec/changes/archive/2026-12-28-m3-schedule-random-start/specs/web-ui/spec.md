## ADDED Requirements

### Requirement: Random start in the Schedule section
While the schedule is on, the Schedule section SHALL offer the random start window in minutes, 0 to 60, 0 meaning off, with one line that says that charging starts up to that much later. "Clear the schedule" SHALL put it back to 0. While a start is delayed, the Charge screen SHALL give the real start time in the banner that waits for the slot, without another text.

#### Scenario: During the delay
- **WHEN** it is 22:05 in a slot from 22:00 and the charge starts at 22:17
- **THEN** the Charge screen says that charging starts at 22:17, and that Boost charges now

#### Scenario: Before the slot
- **WHEN** it is 21:00 and the start of 22:00 is delayed to 22:17
- **THEN** the Charge screen says that charging starts at 22:17

#### Scenario: Window out of range
- **WHEN** the user types 61
- **THEN** the page says which values are possible and nothing is stored

#### Scenario: Schedule cleared
- **WHEN** a window of 30 min is stored and the user clears the schedule
- **THEN** the document sent has `random_start_min` 0
