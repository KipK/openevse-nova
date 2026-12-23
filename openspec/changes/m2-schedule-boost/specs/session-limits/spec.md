# Spec Delta

## MODIFIED Requirements

### Requirement: A resume ends a reached limit
With the limit reached, a resume command, a short press that acts as a resume, a Boost, and a change from mode Off to another mode SHALL end the limit first, then follow their own rules as if it had never been set. A refused one SHALL leave the limit reached. With the limit not reached, none of them SHALL change it.

#### Scenario: Resume without limit
- **WHEN** the limit was reached more than 30 s ago, every other gate is open, and the user sends resume
- **THEN** no limit is in force, `$FE` is sent without waiting for the resume dwell, and the charge goes on without a limit

#### Scenario: Short press
- **WHEN** the limit was reached more than 30 s ago and a short press arrives with every other gate open
- **THEN** the charge resumes and no limit is in force

#### Scenario: Resume too soon
- **WHEN** the limit was reached 10 s ago and the user sends resume
- **THEN** it is refused as "too soon" with 20 s left, and the limit stays reached

#### Scenario: Resume with another gate closed
- **WHEN** the limit is reached, the heartbeat is unavailable, and the user sends resume
- **THEN** it is refused with the closed gates and the limit stays reached

#### Scenario: Resume at night in mode Solar
- **WHEN** the limit was reached in mode Solar and the user sends resume with no surplus
- **THEN** the limit ends, and the charge waits for the sun as after any accepted resume

#### Scenario: Resume before the limit is reached
- **WHEN** a limit of 7200 s has 3600 s counted, the user pauses, then resumes
- **THEN** the limit is still in force with 3600 s counted

#### Scenario: Boost
- **WHEN** the limit was reached more than 30 s ago in mode Solar and the user starts a Boost with no surplus
- **THEN** no limit is in force and `$FE` is sent
