## ADDED Requirements

### Requirement: The wait for a start is named
When Nova writes the display and `manual-start` holds the charge, the first line SHALL be `Press Start`, or `Attend Demarrer` in French; without a car it SHALL be the one shown without `manual-start`: the cause that holds the current, else the one of a free charger. A fault, the temperature, Off, a user pause, an update and a cause that needs the web page SHALL come before it; a reached limit and a lack of current SHALL come after it.

#### Scenario: Car waiting
- **WHEN** a car waits by `manual-start`
- **THEN** within 3000 ms the first line is `Press Start`

#### Scenario: No car
- **WHEN** `manual-start` alone holds the charge and a fresh reading shows no car
- **THEN** the first line is `Ready` with the permitted current, or `Libre` in French

#### Scenario: No car and no room
- **WHEN** a fresh reading shows no car, and load shedding leaves less than 6000 mA
- **THEN** the first line is `Home power high`, or `Delestage` in French

#### Scenario: Started without room
- **WHEN** the start is given while load shedding holds the charge
- **THEN** the first line names the house power, no longer the start

