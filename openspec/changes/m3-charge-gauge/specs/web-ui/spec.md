# Spec Delta

## ADDED Requirements

### Requirement: The status block shows the progress of the charge
While a vehicle is connected and the state is live, the status block of the Charge screen SHALL fill from its start edge, in proportion to the first of these that is available:

1. with a range limit in force, the present range over its target;
2. the state of charge of the car;
3. what a time or energy limit has used, over its target.

Without any of them the block SHALL be a plain colour, with no empty part. With a state of charge and a limit on it, a dashed line SHALL mark the target.

#### Scenario: Battery with a limit
- **WHEN** a charge runs, the state of charge is 62 % and a limit of 80 % is in force
- **THEN** the block is filled to 62 %, a dashed line is at 80 %, and the screen shows 62 of 80 % in words

#### Scenario: Battery without a limit
- **WHEN** a charge runs, the state of charge is 62 % and no limit is in force
- **THEN** the block is filled to 62 % and has no dashed line

#### Scenario: Battery and an energy limit
- **WHEN** the state of charge is 62 % and `session_limit` is {"target_wh": 10000, "used_wh": 4200, "reached": false}
- **THEN** the block is filled to 62 % and has no dashed line

#### Scenario: Energy limit without a battery value
- **WHEN** no state of charge is available and `session_limit` is {"target_wh": 10000, "used_wh": 4200, "reached": false}
- **THEN** the block is filled to 42 %

#### Scenario: Range limit
- **WHEN** a range limit of 300 km is in force, the range is 240 km and the state of charge is 62 %
- **THEN** the block is filled to 80 %

#### Scenario: Nothing to follow
- **WHEN** a charge runs with no vehicle value and no limit, or with only a range and no range limit
- **THEN** the block is a plain colour

#### Scenario: Battery value lost
- **WHEN** a limit of 80 % is in force and the state of charge is not available
- **THEN** the block is a plain colour with no dashed line

#### Scenario: Old battery value
- **WHEN** the state of charge arrived more than 3600 s ago
- **THEN** the block is still filled to it, and the value in words is marked as old

#### Scenario: Unplugged
- **WHEN** no vehicle is connected and a limit is in force or a state of charge is available
- **THEN** the block is a plain colour

#### Scenario: Connection or controller lost
- **WHEN** the browser lost Nova, or the controller link is down, or Nova is stalled
- **THEN** the block shows no progress and no dashed line

### Requirement: The gauge stays readable and exact
The fill of the status block SHALL stay between 0 and 100 %. Every value it draws SHALL also be on the screen in words. Text over the full part and over the empty part SHALL keep a contrast of at least 4.5:1 in the light and dark themes.

#### Scenario: Value above the target
- **WHEN** a range limit of 300 km is in force and the range is 312 km
- **THEN** the block is full and nothing goes past its edge

#### Scenario: Limit at one hundred percent
- **WHEN** a limit of 100 % is in force
- **THEN** the dashed line is inside the block, and the page does not scroll sideways

#### Scenario: Power over the edge of the fill
- **WHEN** the power is written partly over the full part and partly over the empty part, in the dark theme
- **THEN** both parts of the text keep a contrast of at least 4.5:1

### Requirement: The status block shows the state at a glance
The status block SHALL carry one large icon behind its text, hidden from screen readers. The first that applies SHALL be used: charger data missing, fault, unplugged unless charging, limit reached, paused by the user or from outside or mode Off, waiting for the schedule, load shedding, Boost, sun, paused, charging, plugged in. The whole icon SHALL stay inside the block.

#### Scenario: Waiting for the sun
- **WHEN** a plugged car waits for the sun in mode Solar
- **THEN** the block shows the sun icon in the informational colour

#### Scenario: Unplugged in mode Solar
- **WHEN** no vehicle is connected in mode Solar and there is no fault
- **THEN** the block shows the unplugged icon in the neutral colour

#### Scenario: Reduced by load shedding
- **WHEN** a charge runs and load shedding sets the current
- **THEN** the block shows the load shedding icon in the warning colour

#### Scenario: Fault while unplugged
- **WHEN** the controller reports a fault and no vehicle is connected
- **THEN** the block shows the fault icon in red

#### Scenario: Controller lost
- **WHEN** the state reports `link: down`
- **THEN** the block shows the icon of missing data, whatever the last status was

#### Scenario: Shortest block
- **WHEN** the UI shows "connecting to the controller" at 360×640
- **THEN** nothing of the icon is outside the block, and the text stays readable

### Requirement: The status block takes the colour of the state
The status block SHALL be red for a fault, else in the warning colour while the banner has the level warning, else accent while charging, neutral when unplugged or in mode Off, and informational otherwise.

#### Scenario: Charging with a warning
- **WHEN** a charge runs and the banner has the level warning
- **THEN** the block has the warning colour, in its full part and in its empty part

#### Scenario: Paused by the user
- **WHEN** a plugged car is paused by the user
- **THEN** the block has the informational colour

## MODIFIED Requirements

### Requirement: The allowed maximum is the permitted current in every state
Every allowed-maximum figure SHALL equal `limits.permitted_ma` of the latest state, including with no vehicle connected. Its block SHALL be neutral, so that the status block alone carries the colour of the state, and amber while the controller link is lost or Nova is stalled.

#### Scenario: Unplugged with a 16 A user limit
- **WHEN** no vehicle is connected, the user limit is 16000 mA and the installer maximum is 32000 mA
- **THEN** the allowed maximum shows 16 A

#### Scenario: Charging
- **WHEN** a charge runs with nothing wrong
- **THEN** the block of the allowed maximum is neutral and the status block has the accent colour
