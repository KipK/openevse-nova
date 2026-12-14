# Spec Delta

## ADDED Requirements

### Requirement: UI responses forbid foreign and inline scripts
Every UI response SHALL carry `Content-Security-Policy: script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'`. The policy SHALL NOT restrict connections, so the event stream works with `ws:` and `wss:`.

#### Scenario: UI shell policy
- **WHEN** a browser requests `/` under an allowed host name
- **THEN** the answer carries that policy

#### Scenario: Injected script
- **WHEN** a string displayed by the UI contains an inline script or event handler
- **THEN** the browser does not execute it

### Requirement: The embedded UI fits its gzip budget
The firmware build SHALL fail when the embedded UI assets total more than 102,400 B gzip as embedded.

#### Scenario: Oversized UI
- **WHEN** the UI directory compresses to more than 102,400 B
- **THEN** the firmware build fails with the measured size
