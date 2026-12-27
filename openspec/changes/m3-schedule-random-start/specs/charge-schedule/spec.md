## ADDED Requirements

### Requirement: A slot can start after a random delay
The schedule SHALL hold a random start window of 0 to 60 min, 0 by default. When Nova goes from outside every slot into one, it SHALL behave as outside every slot for a delay of whole minutes, from 0 to the window, and at most half the real time from that start to the next moment outside every slot. The end of the slot SHALL NOT move.

#### Scenario: Delayed start
- **WHEN** the window is 30 min, the slot is 22:00 to 06:00 and the delay of the day is 17 min
- **THEN** charging starts between 22:17:00 and 22:18:00 and pauses at 06:00

#### Scenario: Never early
- **WHEN** any window, slot, day and charger are taken
- **THEN** no charge starts before the planned start of the slot because of the window

#### Scenario: Slots that touch, with a window
- **WHEN** one slot ends at 00:00 and another starts at 00:00 the same night, with a window of 30 min
- **THEN** a charge runs through midnight without a pause

#### Scenario: Start inside another slot
- **WHEN** the slots are 22:00 to 06:00 and 23:00 to 01:00, with a window of 60 min
- **THEN** only the start of 22:00 is delayed, and the slot of 23:00 changes nothing

#### Scenario: Short slot
- **WHEN** the slot lasts 20 min and the window is 60 min
- **THEN** the delay is at most 10 min

#### Scenario: Slot cut short by summer time
- **WHEN** the slot is 01:50 to 03:10 in Paris on the night when 02:00 becomes 03:00, and the window is 60 min
- **THEN** the delay is at most 10 min, and the slot still charges

#### Scenario: Summer time begins during the delay
- **WHEN** the slot is 01:50 to 06:00 on the same night, with a delay of 30 min
- **THEN** charging starts between 03:20:00 and 03:21:00

#### Scenario: Repeated hour
- **WHEN** the slot is 01:50 to 06:00 in Paris on the night when 03:00 becomes 02:00, with a delay of 20 min
- **THEN** charging starts at 02:10 and is not paused when the clock goes back to 02:00

#### Scenario: Always in a slot
- **WHEN** the slots cover the whole week
- **THEN** no delay applies

#### Scenario: Window set to 0 during the delay
- **WHEN** the user sets the window to 0 during a delay
- **THEN** the slot applies at once

### Requirement: The delay is fixed for a start and spread between chargers
The delay of a start SHALL stay the same after a restart, a clock correction or a new plug-in. It SHALL be spread over the window between chargers and between days.

#### Scenario: Restart during the delay
- **WHEN** Nova restarts at 22:05 with a delay of 17 min for this start
- **THEN** charging starts at the same time as without the restart

#### Scenario: Neighbouring chargers
- **WHEN** 1000 chargers with consecutive identifiers have the same slot and a window of 30 min
- **THEN** every minute of the window is used, and none by more than twice its share

### Requirement: The delay holds back only the slot
During the delay, a Boost SHALL start at once, the sun option SHALL decide as outside the slots, and a resume by the user SHALL be accepted as a wait for the schedule. The next schedule change reported SHALL be the end of the delay, before the slot as well as during the delay.

#### Scenario: Boost during the delay
- **WHEN** the user starts a Boost during the delay
- **THEN** the charge starts without waiting for the delay

#### Scenario: Sun during the delay
- **WHEN** the sun option is on, the delay runs, and the surplus allows 8 A steadily
- **THEN** the car charges at 8 A, and at its user limit once the delay ends

#### Scenario: Time shown before the slot
- **WHEN** it is 21:00, the slot starts at 22:00 and its delay is 17 min
- **THEN** the next change reported is 22:17

## MODIFIED Requirements

### Requirement: Mode Scheduled charges in the slots
In mode Scheduled and in a slot, once the delay of "A slot can start after a random delay" has passed, Nova SHALL decide as in mode Normal. Outside every slot, without the sun option, the gate "waiting for the schedule" SHALL be closed. At the end of a slot the charge SHALL pause; at the start of the next one it SHALL resume by the rules of a pause by Nova.

#### Scenario: Plugged in the evening
- **WHEN** the mode is Scheduled with a slot 22:00 to 06:00 and a car is plugged in at 19:00
- **THEN** it is paused by Nova for the gate "waiting for the schedule", and with no random start window, charging starts between 22:00:00 and 22:01:00

#### Scenario: End of the slot
- **WHEN** a charge runs at 06:00 when the slot ends, without the sun option
- **THEN** `$FS` is sent by 06:00:04, and charging starts by itself at the next slot if the car is still connected

#### Scenario: User pause before the slot
- **WHEN** the user paused the charge at 21:00 and the slot starts at 22:00
- **THEN** no `$FE` is sent until the user resumes

#### Scenario: Load shedding in a slot
- **WHEN** the load shedding cap is 0 mA during a slot
- **THEN** the charge is paused as in mode Normal
