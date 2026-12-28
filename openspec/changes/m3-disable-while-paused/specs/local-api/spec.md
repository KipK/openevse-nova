## ADDED Requirements

### Requirement: Wake option in the API
`GET` and `PUT /api/v1/installer/wake` SHALL read and store `wake_vehicle`, true or false, and answer the document as stored. The route SHALL belong to the page Vehicle. A change SHALL increase `installer.system_rev`, and no stream message SHALL carry the field.

#### Scenario: Stored
- **WHEN** an installer session puts {"wake_vehicle": true}
- **THEN** the response is 200 with the same document, the next resume uses it without a restart of Nova, and every stream client receives a higher `installer.system_rev`

#### Scenario: Page protected
- **WHEN** the page Vehicle is protected and a client without a session reads or writes the resource
- **THEN** the response is 401 "unauthorized" and nothing changes

#### Scenario: Write failed
- **WHEN** the write fails
- **THEN** the response is 503 "storage_error" and the option before stays in force
