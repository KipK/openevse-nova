## ADDED Requirements

### Requirement: Figures have one decimal at most
The web page SHALL show every figure with one decimal at most, and without a decimal when it is whole.

#### Scenario: Power and energy
- **WHEN** the power is 7286 W and the session energy 7857 Wh
- **THEN** the page shows 7.3 kW and 7.9 kWh

#### Scenario: Whole figure
- **WHEN** the allowed maximum is 16000 mA
- **THEN** the page shows 16 A

### Requirement: The Charge screen shows the current with the power
The Charge screen SHALL show the measured current in the same block as the power, in smaller type: under the power during a charge, beside it on the shortest screens. It SHALL follow the power when it is greyed, and SHALL be absent when no current is known. The word "Power" SHALL be given to screen readers only: "kW" says it on screen.

#### Scenario: Charging with a battery value
- **WHEN** a charge runs at 7286 W and 31680 mA and the car gives its state of charge
- **THEN** the block shows 7.3 kW with 31.7 A under it, and the battery has its own tile

### Requirement: The details say that the link and the cable are in order
In the details the controller communication SHALL read "OK" while it limits nothing, and the cable SHALL show `cable_at_least_ma` as "32 A or more" while it limits nothing and that value is known. Like the other values they SHALL be greyed when the page has lost Nova, and hidden when the link is down.

#### Scenario: Cable that limits nothing
- **WHEN** the link is up and `cable_at_least_ma` is 32000
- **THEN** the details show "OK" for the controller communication and "32 A or more" for the cable

#### Scenario: Cable not read
- **WHEN** `cable_at_least_ma` is absent and `caps.cable` is null
- **THEN** the details show "—" for the cable

## MODIFIED Requirements

### Requirement: The Charge screen shows the car's battery
While a vehicle is connected and the state of charge is available, or else the range, the Charge screen SHALL show it in a tile of its own. A value older than 3600 s, or of unknown age, SHALL be marked as old. The details SHALL list the available vehicle values and the age. Without a vehicle source nothing about them SHALL be shown.

#### Scenario: Battery at sixty-two percent
- **WHEN** the state of charge is 62 % and a charge runs
- **THEN** the screen shows 62 %, and the details show 62 % and the measured current

#### Scenario: Old value
- **WHEN** the state of charge arrived 3 h ago
- **THEN** it is marked as old and the details say that it was updated 3 h ago

#### Scenario: Car unplugged
- **WHEN** the state of charge is available and no vehicle is connected
- **THEN** the screen has no tile for the car, and the details still list the state of charge

#### Scenario: No vehicle topic
- **WHEN** `vehicle` is `null`
- **THEN** the screen and the details are those of a unit without vehicle data

#### Scenario: Remaining time not available
- **WHEN** the car's remaining time is `null`, also just after a new state
- **THEN** the details show no remaining time

#### Scenario: Smallest phone
- **WHEN** a vehicle limit is in force or reached at 360×640 in French with every warning
- **THEN** the screen does not scroll
