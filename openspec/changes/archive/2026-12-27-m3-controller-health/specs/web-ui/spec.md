## ADDED Requirements

### Requirement: Status shows the charger health
Status SHALL show the fault counters and the state of each safety check, with no control and no request of its own. A check that is not reported SHALL say so. While the link is not up or the state is outdated, the panel SHALL say that these are the last known values.

#### Scenario: Counters
- **WHEN** the health holds 0 GFCI trips, 14 missing grounds and 0 stuck relays
- **THEN** Status shows the three counts with their names

#### Scenario: Controller lost
- **WHEN** the link goes down after the health was read
- **THEN** the panel keeps the values and says that they are the last known ones

#### Scenario: GFCI self-test off
- **WHEN** only the GFCI self-test is off
- **THEN** Status shows it as off, in a neutral style, and no warning badge appears

#### Scenario: Ground check off
- **WHEN** the ground check is off
- **THEN** a warning badge opens a detail that leads to the health panel, where the check is emphasised

### Requirement: The Charge screen explains a thermal reduction
While `limits.temperature_ma` is not null, the Charge screen SHALL say that the charger is hot, with the current applied, in place of the binding limit; a fault or a reached limit SHALL be shown instead of it. A message of the schedule, load shedding or the sun SHALL follow in the same banner. The status block SHALL have the warning colour, and the reduction SHALL NOT be counted again among the other notices. The layout rules of the Charge screen SHALL hold.

#### Scenario: Charging hot
- **WHEN** the charger charges with `limits.temperature_ma` 12000 and `permitted_ma` 20000
- **THEN** the screen says that the current is lowered to 12 A because the charger is hot, in the warning colour, and announces no other notice

#### Scenario: Hot during load shedding
- **WHEN** load shedding sets the permitted current to 10 A and the controller applies 6 A because of its temperature
- **THEN** the banner says first that the charger is hot, with 6 A, then what load shedding says, with 10 A

#### Scenario: Hot while following the sun
- **WHEN** the sun sets the permitted current to 10 A and the controller applies 6 A because of its temperature
- **THEN** the banner says first that the charger is hot, with 6 A, then that the charge follows the sun, up to 10 A

#### Scenario: Smallest phone
- **WHEN** this is shown at 360×640 in French with every warning, with or without a load shedding or solar message
- **THEN** the screen fits without scrolling

### Requirement: Controller faults have a name
The UI SHALL name each fault state of the controller in French and in English, with its number. An unknown number SHALL still be shown.

#### Scenario: Cable fault
- **WHEN** the fault state is 16
- **THEN** the UI says that no cable rating was found, with code 16

#### Scenario: Unknown fault
- **WHEN** the fault state is 13
- **THEN** the UI shows an unknown controller fault with code 13
