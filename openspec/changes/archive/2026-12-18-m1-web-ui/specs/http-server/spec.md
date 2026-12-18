# Spec Delta

## MODIFIED Requirements

### Requirement: Commands always find a connection
The server SHALL accept at least 3 concurrent HTTP connections on the station interface in addition to the at most 4 long-lived clients (WebSocket clients and firmware uploads), and SHALL keep at least 1 HTTP connection of the access point free of WebSocket clients, so that WebSocket sessions can never take the connections needed for commands.

#### Scenario: Three WebSocket clients and a pause
- **WHEN** 3 WebSocket clients are connected and 2 more HTTP clients hold idle connections
- **THEN** a pause command from a third HTTP client is answered

#### Scenario: Four WebSocket clients and a pause
- **WHEN** 4 WebSocket clients are connected and 2 more HTTP clients hold idle connections
- **THEN** a pause command from a third HTTP client is answered

#### Scenario: WebSocket clients over the access point and a pause
- **WHEN** a WebSocket client is connected through the access point and a second client asks for a WebSocket upgrade through it
- **THEN** the second upgrade is refused with 503 `too_many_clients` before any upgrade, and a pause command sent through the access point is answered

## ADDED Requirements

### Requirement: UI responses forbid foreign and inline scripts
The `Content-Security-Policy` of every UI response SHALL include `script-src 'self'`, `object-src 'none'` and `base-uri 'none'` in addition to the `frame-ancestors 'none'` the embedded UI already carries; the value sent is `script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'`. The policy SHALL NOT contain `default-src`, `connect-src` or `style-src`, so the event stream works with `ws:` and `wss:` and the styles the UI injects at run time apply.

#### Scenario: UI shell policy
- **WHEN** a browser requests `/` under an allowed host name
- **THEN** the answer carries that policy, with no `default-src`, `connect-src` or `style-src` directive

#### Scenario: Injected script
- **WHEN** a string displayed by the UI contains an inline script or event handler
- **THEN** the browser does not execute it

### Requirement: The embedded UI fits its gzip budget
The firmware build SHALL fail when the embedded UI assets total more than 92,160 B gzip as embedded.

#### Scenario: Oversized UI
- **WHEN** the UI directory compresses to more than 92,160 B
- **THEN** the firmware build fails with the measured size
