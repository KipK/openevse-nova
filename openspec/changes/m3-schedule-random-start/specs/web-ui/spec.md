## ADDED Requirements

### Requirement: Random start in the Schedule section
The Schedule section SHALL offer the random start window in minutes, 0 meaning off, with one line that says that the charge starts up to that much later. While a start is delayed, the Charge screen SHALL give the real start time.

#### Scenario: During the delay
- **WHEN** it is 22:05 in a slot from 22:00 and the charge starts at 22:17
- **THEN** the Charge screen says that the charge starts at 22:17
