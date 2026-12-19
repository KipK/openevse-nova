## ADDED Requirements

### Requirement: State shows a firmware update hold
While a firmware update hold is in force, the state SHALL list `firmware_update` in `closed_gates`, and a resume command SHALL be answered 409 `gate_closed` listing it. The contract SHALL list the gate name `firmware_update`, the firmware upload's 409 code `charge_in_progress` and the console refusal reason `firmware_update`, without a change of `api_version`.

#### Scenario: State during a held upload
- **WHEN** a held Nova upload has received 400000 of 935312 B and another client reads `/api/v1/state`
- **THEN** `status` is `paused` with `paused_by` `gate`, `closed_gates` contains `firmware_update`, and `firmware_update.received_bytes` is 400000 or more

#### Scenario: Resume during a held upload
- **WHEN** a client posts to `/api/v1/commands/resume` while the update hold is in force
- **THEN** the response is 409 with code `gate_closed` listing `firmware_update`

#### Scenario: Contract carries the new names
- **WHEN** the host test suite renders the 409 `charge_in_progress` of the firmware route and a state with the gate `firmware_update` closed
- **THEN** both validate against `api/openapi.yaml`
