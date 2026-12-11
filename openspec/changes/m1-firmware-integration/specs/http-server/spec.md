# Spec Delta

## Purpose

Defines the HTTP and WebSocket server that carries the v1 API on the device: how many connections it keeps for commands, how long a slow or hostile peer can hold one, and how embedded UI assets are served with their security and cache headers.

## ADDED Requirements

### Requirement: Commands always find a connection
The server SHALL accept at least 4 concurrent HTTP connections on the station interface in addition to the at most 3 WebSocket clients, and SHALL keep at least 1 HTTP connection of the access point free of WebSocket clients, so that WebSocket sessions can never take the connections needed for commands.

#### Scenario: Three WebSocket clients and a pause
- **WHEN** 3 WebSocket clients are connected and 3 more HTTP clients hold idle connections
- **THEN** a pause command from a fourth HTTP client is answered

#### Scenario: WebSocket clients over the access point and a pause
- **WHEN** a WebSocket client is connected through the access point and a second client asks for a WebSocket upgrade through it
- **THEN** the second upgrade is refused with 503 `too_many_clients` before any upgrade, and a pause command sent through the access point is answered

### Requirement: Slow peers are cut off
Every connection SHALL be closed when request headers and body are not received within 5 s, when an idle kept-alive connection sends no new request within 1 s, when a response or WebSocket message has its first kilobyte not written within 2 s, any further one within 4 s (smoltcp's minimum retransmission timeout, 1 s, doubles: a segment lost twice stalls 3 s), or all within 30 s. Cutting a response off SHALL release everything the handler held, including a factory reset's erase order.

#### Scenario: Slowloris on every connection
- **WHEN** clients open every HTTP connection and send one header byte per second
- **THEN** each connection is closed after at most 5 s and a pause command sent afterwards is answered

#### Scenario: Largest UI asset on a slow link
- **WHEN** a client on a link that takes about 1 KB per round trip downloads the largest UI asset, which takes longer than 2 s to write
- **THEN** the asset is written whole within 30 s, while a reader that stops taking data is cut within 4 s of the last kilobyte it took

#### Scenario: Zero-window reader of a reset answer
- **WHEN** a client starts a factory reset and stops reading before the 202 answer is written
- **THEN** the write is abandoned within 2 s, the erase still runs, and Nova restarts

#### Scenario: WebSocket client that never reads
- **WHEN** a WebSocket client stops reading its socket
- **THEN** its session is closed within 2 s of the first blocked frame (4 s if that message is over 1 KB) and its client slot is freed

### Requirement: Embedded UI assets carry security and cache headers
Static UI assets SHALL be served from the firmware image, pre-compressed, with `Content-Encoding: gzip`. Every UI response SHALL carry `Content-Security-Policy: frame-ancestors 'none'`. Every asset SHALL be served with `Cache-Control: no-cache` and an `ETag` derived from its content, and SHALL answer 304 to a matching `If-None-Match`. UI routes SHALL apply the same Host check as the API.

#### Scenario: UI shell
- **WHEN** a browser requests `/` under an allowed host name
- **THEN** the answer is 200 with gzip encoding, `frame-ancestors 'none'`, `no-cache` and an `ETag`

#### Scenario: Revalidation
- **WHEN** the browser requests `/` again with the `ETag` it received
- **THEN** the answer is 304 without a body

#### Scenario: Rebinding host on the UI
- **WHEN** `/` is requested with a Host header that is not an allowed name
- **THEN** the answer is 403 `origin_rejected`
