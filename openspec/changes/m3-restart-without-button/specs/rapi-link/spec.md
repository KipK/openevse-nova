## ADDED Requirements

### Requirement: A refused feature write is told apart
A feature request SHALL end as "write refused by the controller" only when two `$FF` of it were answered `$NK` with the matching sequence id, with a fresh `$GE` between the two, and none was answered `$OK`. This outcome is distinct from every other failure, a refused `$GE` included, and the `$FF` SHALL NOT be sent again after it in the same sync generation.

#### Scenario: Write refused
- **WHEN** `$GE` shows the button enabled and two `$FF B 0` in a row are answered `$NK` with the matching sequence id
- **THEN** the request ends as "write refused by the controller" and no other `$FF` is sent

#### Scenario: Reading refused
- **WHEN** the `$GE` of the request is answered `$NK` with the matching sequence id
- **THEN** the request ends with another outcome than "write refused by the controller"

#### Scenario: Refused after a lost answer
- **WHEN** the first `$FF B 0` gets no answer, `$GE` still shows the button enabled, and the next two are answered `$NK` with the matching sequence id
- **THEN** the request ends as "write refused by the controller"

### Requirement: A feature write without a verdict is not "not followed"
A feature request SHALL end as "not followed" only when a `$FF` of it was answered `$OK`; with neither an `$OK` nor two refusals after its 3 attempts, and `$GE` still showing the old state, it SHALL end as failed.

#### Scenario: No answer to any write
- **WHEN** the three `$FF B 0` get no answer and `$GE` still shows the button enabled
- **THEN** the request ends as failed, not as "not followed"

#### Scenario: One false refusal
- **WHEN** a controller that has a button answers the first `$FF B 0` with `$NK` and the matching sequence id, because the frame was damaged on its way, and `$OK` to the next
- **THEN** the request ends as applied if `$GE` then shows the button disabled, as "not followed" if it never does

#### Scenario: Refused and acknowledged
- **WHEN** one of the first two `$FF B 0` is answered `$OK`, the others `$NK` with the matching sequence id, and `$GE` still shows the button enabled
- **THEN** the request ends as "not followed"
