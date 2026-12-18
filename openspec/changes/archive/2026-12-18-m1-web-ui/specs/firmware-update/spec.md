# Spec Delta

## MODIFIED Requirements

### Requirement: Only one update runs at a time
The firmware SHALL run at most one firmware update at a time. A second upload SHALL get 409 `update_in_progress`, and an upload while a factory reset holds its latch SHALL get 503 `busy`. An upload SHALL take one of the long-lived connection slots that WebSocket clients use, under the same totals (at most 4, at most 1 through the access point).

#### Scenario: Second upload during an update
- **WHEN** an update is receiving data and another installer request posts an image
- **THEN** the second request gets 409 `update_in_progress` and the first update continues

#### Scenario: Upload with the long-lived slots full
- **WHEN** 4 WebSocket clients are connected and an installer posts an image
- **THEN** the response is 503 `too_many_clients`, and the connections kept for commands are unchanged
