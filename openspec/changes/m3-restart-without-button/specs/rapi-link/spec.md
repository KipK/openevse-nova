## ADDED Requirements

### Requirement: A refused feature write is told apart
The outcome of a feature request SHALL tell a `$FF` refused by `$NK` with the matching sequence id from every other failure, a refused `$GE` of the same request included. A refused `$FF` SHALL NOT be sent again in the same sync generation. A request SHALL end as "not followed" only when a `$FF` of it was answered `$OK`; without any final answer it SHALL end as failed.

#### Scenario: Write refused
- **WHEN** `$GE` shows the button enabled and `$FF B 0` is answered `$NK` with the matching sequence id
- **THEN** the request ends as "write refused by the controller" and no other `$FF` is sent

#### Scenario: Reading refused
- **WHEN** the `$GE` of the request is answered `$NK` with the matching sequence id
- **THEN** the request ends with another outcome than "write refused by the controller"

#### Scenario: No answer to any write
- **WHEN** the three `$FF B 0` get no answer and `$GE` still shows the button enabled
- **THEN** the request ends as failed, not as "not followed"

#### Scenario: Second write refused
- **WHEN** the first `$FF B 0` gets no answer, `$GE` still shows the button enabled, and the second is answered `$NK` with the matching sequence id
- **THEN** the request ends as "write refused by the controller"
