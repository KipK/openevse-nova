## ADDED Requirements

### Requirement: Packs are served to the page
`GET /api/v1/languages/{code}` SHALL serve a kept pack as compressed JSON with an `ETag`, `Cache-Control: no-cache` and 304 on a match, and SHALL answer 404 for a language that is not kept. `info` SHALL list the languages kept, each with its code and version.

#### Scenario: Pack read twice
- **WHEN** a browser asks again for a pack with the `ETag` it received
- **THEN** the response is 304 without a body

#### Scenario: Language not kept
- **WHEN** a browser asks for the pack of `es` and only `fr` is kept
- **THEN** the response is 404 `not_found`

### Requirement: Languages are added and removed by route
`PUT /api/v1/languages/{code}` without a body SHALL download the language and answer 200 once it is stored. `DELETE` SHALL remove it and answer 204, also when it was not kept. Neither SHALL need a session; both SHALL keep the Host and Origin rules. `PUT /api/v1/installer/languages/{code}` SHALL need an installer session and take the pack as `application/gzip`. The contract SHALL list the routes, without a change of `api_version`.

#### Scenario: Foreign page
- **WHEN** a page of another origin sends `PUT` or `DELETE` for a language
- **THEN** the response is 403 and nothing changes

#### Scenario: Two at once
- **WHEN** a language is asked for while another one is being downloaded
- **THEN** the response is 503 `busy` and the first download goes on

#### Scenario: No clock
- **WHEN** the wall clock is unset and a language is asked for
- **THEN** the response is 409 `clock_not_set` and MQTT stays connected
