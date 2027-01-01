## ADDED Requirements

### Requirement: Packs are served to the page
`GET /api/v1/languages/{code}` SHALL serve a kept pack as compressed JSON with an `ETag`, `Cache-Control: no-cache` and 304 on a match, and SHALL answer 404 for a language that is not kept. `info` SHALL list the languages kept in `languages`, each with its `code` and `version`, an empty list when there is none.

#### Scenario: Pack read twice
- **WHEN** a browser asks again for a pack with the `ETag` it received
- **THEN** the response is 304 without a body

#### Scenario: Language not kept
- **WHEN** a browser asks for the pack of `es` and only `fr` is kept
- **THEN** the response is 404 `not_found`

#### Scenario: Settings stored meanwhile
- **WHEN** a pack is read while a store of the settings runs
- **THEN** the store is not delayed by more than one read of 3,436 B, and the pack arrives whole

### Requirement: Languages are added and removed by route
`PUT /api/v1/languages/{code}` without a body SHALL download the language and answer 200 once it is stored. `DELETE` SHALL remove it and answer 204, also when it was not kept. Neither SHALL need a session; both SHALL keep the Host and Origin rules. The contract SHALL list the routes, without a change of `api_version`.

#### Scenario: Foreign page
- **WHEN** a page of another origin sends `PUT` or `DELETE` for a language
- **THEN** the response is 403 and nothing changes

#### Scenario: Two at once
- **WHEN** a language is asked for or removed while another one is being downloaded
- **THEN** the response is 503 `busy` and the first download goes on

#### Scenario: No clock
- **WHEN** the wall clock is unset and a language is asked for
- **THEN** the response is 409 `clock_not_set` and MQTT stays connected

### Requirement: An installer route takes a pack
`PUT /api/v1/installer/languages/{code}` SHALL need an installer session, take the pack as `application/gzip` with a `Content-Length`, and answer 200 once it is stored.

#### Scenario: Other media type
- **WHEN** an installer sends a pack as `application/json`
- **THEN** the response is 415 `unsupported_media_type` and nothing is written

## MODIFIED Requirements

### Requirement: Display text resource
`GET` and `PUT /api/v1/installer/display-text` SHALL read and store `display_text`: `controller`, `en`, `fr`, `es`, `de`, `cs`, `nl`, `it` or `pt`, and `off_at_rest`, whether the display that Nova writes goes off at rest, on the page Light and screen: without an open page they SHALL need an installer session. A `PUT` SHALL answer 200 with the stored document once it is stored, and apply without a restart. Another value SHALL answer 422 `invalid_field` with the field's name and change nothing.

#### Scenario: Stored and applied
- **WHEN** an installer session puts `fr` with `off_at_rest` true
- **THEN** the response is 200, `GET` returns the same document, and the display changes to French without a restart

#### Scenario: Unknown language
- **WHEN** an installer session puts `ja` with `off_at_rest` true
- **THEN** the response is 422 with field "display_text" and nothing changes

#### Scenario: Page protected, then open
- **WHEN** a client without a token reads and writes the resource, before and after the installer opens Light and screen
- **THEN** both answers are 401 before, and 200 after

#### Scenario: Not the kind of display
- **WHEN** the display text is changed
- **THEN** `installer/controller/display` returns the same document as before

#### Scenario: One field missing
- **WHEN** an installer session puts `display_text` alone
- **THEN** the response is 400 `invalid_body` and nothing changes
