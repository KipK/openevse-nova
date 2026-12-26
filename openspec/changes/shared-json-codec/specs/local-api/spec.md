## MODIFIED Requirements

### Requirement: Requests are strict and bounded
The API SHALL refuse with 400 a body that is not valid JSON, has an unknown field or a wrong type; with 413 a body over 1024 bytes; and with 415 a write whose media type is not exactly application/json (an optional charset=utf-8 parameter allowed). No input SHALL cause a panic or unbounded memory use.

#### Scenario: Misspelled field
- **WHEN** a client posts {"limit_a": 10} to /api/v1/commands/permanent-limit
- **THEN** the response is 400 with code "invalid_body" and the limit is unchanged

#### Scenario: Look-alike media type
- **WHEN** a client posts a valid body with Content-Type "text/plain; application/json"
- **THEN** the response is 415 and nothing is applied

#### Scenario: Oversized body
- **WHEN** a client posts 2000 bytes to any endpoint
- **THEN** the response is 413 and nothing is applied

#### Scenario: Arbitrary request
- **WHEN** arbitrary method, path, header and body bytes are submitted
- **THEN** the API returns a status code without panic

#### Scenario: List that starts with a comma
- **WHEN** an installer puts a body with `"extra_host_names": [,"a"]`
- **THEN** the response is 400 with code "invalid_body" and nothing is stored

#### Scenario: Mode written as an object
- **WHEN** a client posts {"mode": {"off": null}} to /api/v1/commands/mode
- **THEN** the response is 400 with code "invalid_body" and the mode is unchanged
