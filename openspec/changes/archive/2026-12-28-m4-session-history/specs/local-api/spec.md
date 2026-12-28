## ADDED Requirements

### Requirement: The session history is one read
`GET /api/v1/history` SHALL answer without login, under the usual Host and Origin checks, with `started_at_s` (UTC s, or null when unknown), `charge_time_s` and `energy_wh`: three lists of the same length, 0 to 50 values, newest session first. The answer SHALL come from memory, without a flash read. No route SHALL change the history, except the factory reset.

#### Scenario: Two sessions
- **WHEN** the newest session has no date, 75 s and 120 Wh, and the one before started at 1798459608 with 7510 s and 12400 Wh
- **THEN** the answer is `{"started_at_s":[null,1798459608],"charge_time_s":[75,7510],"energy_wh":[120,12400]}`

#### Scenario: No session
- **WHEN** no session was ever listed
- **THEN** the answer is 200 with three empty lists

#### Scenario: Largest answer
- **WHEN** 50 sessions hold the largest values
- **THEN** the answer fits in the ordinary reply buffer

#### Scenario: Other site or method
- **WHEN** a page of another origin reads the history, or a client sends DELETE to it
- **THEN** the answers are 403 `origin_rejected` and 405

#### Scenario: Session just ended
- **WHEN** a client reads the history after a state whose `energy.session_open` became false for a session of 5000 Wh
- **THEN** that session is the first of the answer
