# Spec Delta

## ADDED Requirements

### Requirement: The status block shows the progress of the charge
While a vehicle is connected and the state is live, the status block of the Charge screen SHALL fill from its start edge, in proportion to the first of:

1. with a range limit, the range over its target, or nothing while the range is not available;
2. the state of charge of the car;
3. what a time or energy limit has used, over its target.

Otherwise the block SHALL be a plain colour. With a state of charge and a limit on it, a dashed line SHALL mark the target.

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

#### Scenario: Range value lost
- **WHEN** a range limit of 300 km is in force, the range is not available and the state of charge is 62 %
- **THEN** the block is a plain colour

#### Scenario: Battery above its limit
- **WHEN** the state of charge is 85 %, a limit of 80 % is in force and it is not reached
- **THEN** the block is filled to 85 %, with the dashed line at 80 %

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
The fill of the status block SHALL stay between 0 and 100 %. Every value it draws SHALL also be on the screen in words. Text over the full part, the empty part and the icon SHALL keep a contrast of at least 4.5:1 in the light and dark themes. An old power SHALL keep the text colour of the block, marked by its underline and its age.

#### Scenario: Value above the target
- **WHEN** a range limit of 300 km is in force and the range is 312 km
- **THEN** the block is full and nothing goes past its edge

#### Scenario: Limit at one hundred percent
- **WHEN** a limit of 100 % is in force
- **THEN** the dashed line is inside the block, and the page does not scroll sideways

#### Scenario: Power over the edge of the fill
- **WHEN** the power is written partly over the full part and partly over the empty part, in the dark theme
- **THEN** both parts of the text keep a contrast of at least 4.5:1

#### Scenario: Old power during a charge
- **WHEN** a charge runs and the power is stale, in the dark theme
- **THEN** the power keeps a contrast of at least 4.5:1 and its age is shown

### Requirement: The status block shows the state at a glance
The status block SHALL carry one large icon, whole inside the block, behind its text and hidden from screen readers. It SHALL be the first that applies of:

1. charger data missing, without a live state;
2. fault;
3. unless charging: unplugged; limit reached; paused by somebody, disabled or mode Off; waiting for the schedule alone;
4. what sets the current: load shedding, Boost, sun;
5. the status: paused, charging, plugged in.

An unknown vehicle presence SHALL NOT count as unplugged.

#### Scenario: Waiting for the sun
- **WHEN** a plugged car waits for the sun in mode Solar and nothing else hinders the charge
- **THEN** the block shows the sun icon in the informational colour

#### Scenario: Unplugged in mode Solar
- **WHEN** no vehicle is connected in mode Solar and there is no fault
- **THEN** the block shows the unplugged icon in the neutral colour

#### Scenario: Mode Off while charging
- **WHEN** the mode is Off and the status is still charging
- **THEN** the block shows the charging icon in the accent colour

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
With a live state the status block SHALL be red for a fault (status `fault` or closed gate `controller_fault`), else neutral when unplugged, else in the warning colour while something hinders the charge (the cable, load shedding, a missing solar value, a schedule turned off, another closed gate), else accent while charging, neutral in mode Off, and informational otherwise.

#### Scenario: Charging with a warning
- **WHEN** a charge runs and the cable limits the current
- **THEN** the block has the warning colour, in its full part and in its empty part

#### Scenario: Lasting notice during a charge
- **WHEN** a charge runs with nothing in its way and the state has the warning `ap_password_default`
- **THEN** the status block has the accent colour and the banner keeps the warning colour

#### Scenario: Paused by the user
- **WHEN** a plugged car is paused by the user and nothing else hinders the charge
- **THEN** the block has the informational colour

#### Scenario: Unplugged with a warning
- **WHEN** no vehicle is connected and the banner has the level warning
- **THEN** the status block is neutral and the banner keeps the warning colour

### Requirement: The status block has a colour without a live state
Without a live state the status block SHALL be red while the controller link is down or unsupported or Nova is stalled, informational while connecting, and neutral with greyed text while the browser has lost Nova or before the first state.

#### Scenario: Browser lost Nova during a charge
- **WHEN** the browser loses Nova and the last state was a charge
- **THEN** the block is neutral, with greyed text and the icon of missing data

## MODIFIED Requirements

### Requirement: The allowed maximum is the permitted current in every state
Every allowed-maximum figure SHALL equal `limits.permitted_ma` of the latest state, including with no vehicle connected. Its block SHALL be neutral, so that the status block alone carries the colour of the state, and amber while the controller link is lost or Nova is stalled.

#### Scenario: Unplugged with a 16 A user limit
- **WHEN** no vehicle is connected, the user limit is 16000 mA and the installer maximum is 32000 mA
- **THEN** the allowed maximum shows 16 A

#### Scenario: Charging
- **WHEN** a charge runs with nothing wrong
- **THEN** the block of the allowed maximum is neutral and the status block has the accent colour

### Requirement: Light and dark themes meet WCAG AA
The UI SHALL offer automatic, light and dark themes. Every text-on-colour pair SHALL have a token per theme, with a contrast of at least 4.5:1 for text and 3:1 for large text and interface graphics in both themes. The empty part of the status block MAY be mixed from two tokens: a browser test SHALL then measure its text. The fill, the dashed line and the large icon of that block repeat what the screen says in words, and are exempt from the 3:1 of graphics.

#### Scenario: Token pair under AA
- **WHEN** a declared text and background token pair has a contrast below its threshold in either theme
- **THEN** the contrast check fails
