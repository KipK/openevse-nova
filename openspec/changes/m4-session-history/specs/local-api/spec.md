## ADDED Requirements

### Requirement: Bounded local session history
GET /api/v1/history SHALL allow local readers without login under the usual Host and Origin checks. It SHALL return 200 JSON with Cache-Control no-store, an opaque `revision`, `total` (0 to 50), `pending` (newest volatile rows included in total), boolean `incomplete` and `items` newest first. Each item SHALL contain only started_at_s (UTC Unix s or null), charge_time_s and energy_wh as whole numbers where present. There SHALL be no history write route.

#### Scenario: Anonymous read [L1, L2]
- **WHEN** a local client requests one undated session of 120 Wh lasting 75 s
- **THEN** the item is {"started_at_s":null,"charge_time_s":75,"energy_wh":120} with no session or vehicle identifier

#### Scenario: Access boundaries [L1, L2]
- **WHEN** a client sends a foreign Origin or tries POST on the history path with an allowed Origin
- **THEN** the first request returns 403 origin_rejected and the second 405, even with an installer token

#### Scenario: No history or storage unavailable [L1]
- **WHEN** an empty healthy history or a history with only one unsaved row after a write failure is read
- **THEN** the first has total and pending 0, incomplete false and items [], and the second has total and pending 1, incomplete true and the row

### Requirement: Session pages belong to one revision
Each response SHALL contain at most five consecutive rows starting at offset (default 0, decimal 0 through 49). Nonzero offsets SHALL require revision. A supplied revision SHALL be 24 lowercase hexadecimal digits. Missing required, malformed, repeated or unknown parameters SHALL return 400 invalid_body. A well-formed stale revision SHALL return 409 history_changed. Reading SHALL require neither a full serialized history buffer nor flash access.

#### Scenario: First and last pages [L1, L2]
- **WHEN** a reader requests six available sessions then requests offset 5 with the returned revision
- **THEN** five rows then one row arrive with the same revision and total 6, and offset 6 gives an empty page

#### Scenario: Invalid request [L1]
- **WHEN** a request supplies offset 5 alone, offset 50, two offsets or an unknown parameter
- **THEN** the response is 400 invalid_body

#### Scenario: Reusable numeric series [L1]
- **WHEN** a reader fetches all ten pages of one full revision with equal timestamps, a backward clock step and an unknown date
- **THEN** the reader obtains all 50 observations once in close order with the original integer values and null date preserved

### Requirement: Announce changes without polling
GET /api/v1/state and WebSocket state SHALL carry history_rev equal to the current opaque history revision. It SHALL change on reboot, list change, pending count change or incomplete status change. Changes SHALL count as state changes for the stream. Neither state nor events SHALL carry the list.

#### Scenario: Concurrent close [L1, L2]
- **WHEN** a qualifying session closes between page requests
- **THEN** state announces a different revision and the old revision returns 409 history_changed

#### Scenario: Save or reboot [L1, L2]
- **WHEN** pending falls from 1 to 0 without a new row and Nova subsequently restarts
- **THEN** the stream announces a new revision on save and a different one in the first state after restart
