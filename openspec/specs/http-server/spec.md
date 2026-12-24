# http-server Specification

## Purpose

Defines the HTTP and WebSocket server that carries the v1 API on the device: how many connections it keeps for commands, how long a slow or hostile peer can hold one, and how embedded UI assets are served with their security and cache headers.

## Requirements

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
Static UI assets SHALL be served from the firmware image, pre-compressed, with `Content-Encoding: gzip`. Every UI response SHALL carry `Content-Security-Policy: frame-ancestors 'none'`. Every asset SHALL be served with `Cache-Control: no-cache` and an `ETag` derived from its content, and SHALL answer 304 to a matching `If-None-Match`.

#### Scenario: UI shell
- **WHEN** a browser requests `/` under an allowed host name
- **THEN** the answer is 200 with gzip encoding, `frame-ancestors 'none'`, `no-cache` and an `ETag`

#### Scenario: Revalidation
- **WHEN** the browser requests `/` again with the `ETag` it received
- **THEN** the answer is 304 without a body

### Requirement: Embedded UI routes apply the API host check
UI routes SHALL apply the same Host check as the API, except that a GET or HEAD received through the provisioning access point with a Host that is not allowed is answered as a captive portal (requirement "The access point sends foreign hosts to the setup page").

#### Scenario: Rebinding host on the UI
- **WHEN** `/` is requested through the station interface with a Host header that is not an allowed name
- **THEN** the answer is 403 `origin_rejected`

#### Scenario: Foreign host on the UI through the access point
- **WHEN** `/` is requested through the provisioning access point with a Host header that is not an allowed name
- **THEN** the answer is a redirect to `http://192.168.4.1/` with an empty body

### Requirement: UI responses forbid foreign and inline scripts
The `Content-Security-Policy` of every UI response SHALL include `script-src 'self'`, `object-src 'none'` and `base-uri 'none'` in addition to the `frame-ancestors 'none'` the embedded UI already carries; the value sent is `script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'`. The policy SHALL NOT contain `default-src`, `connect-src` or `style-src`, so the event stream works with `ws:` and `wss:` and the styles the UI injects at run time apply.

#### Scenario: UI shell policy
- **WHEN** a browser requests `/` under an allowed host name
- **THEN** the answer carries that policy, with no `default-src`, `connect-src` or `style-src` directive

#### Scenario: Injected script
- **WHEN** a string displayed by the UI contains an inline script or event handler
- **THEN** the browser does not execute it

### Requirement: The embedded UI fits its gzip budget
The firmware build SHALL fail when the embedded UI assets total more than 110,592 B gzip as embedded.

#### Scenario: Oversized UI
- **WHEN** the UI directory compresses to more than 110,592 B
- **THEN** the firmware build fails with the measured size

### Requirement: The access point sends foreign hosts to the setup page
Through the provisioning access point, a GET or HEAD with a present Host that is not allowed, for a path outside `/api/` and `/debug/`, SHALL get a 302 to `http://192.168.4.1/?portal` for a connectivity-probe path, and to `http://192.168.4.1/` for any other path. The answer SHALL have an empty body and `Cache-Control: no-store`, and SHALL close the connection. Any other request with a Host that is not allowed SHALL keep its 403.

#### Scenario: Address typed in a browser
- **WHEN** a browser on the access point requests `http://example.com/news`
- **THEN** the answer is 302 to `http://192.168.4.1/` with an empty body

#### Scenario: API path under a foreign host
- **WHEN** a client on the access point requests `GET /api/v1/state` with Host `evil.example`
- **THEN** the answer is 403 `origin_rejected` and contains no state

#### Scenario: Write under a foreign host
- **WHEN** a client on the access point posts to `/` with Host `evil.example`
- **THEN** the answer is 403 `origin_rejected`

#### Scenario: Foreign host through the station
- **WHEN** a host on the owner's network requests `/generate_204` with Host `connectivitycheck.gstatic.com`
- **THEN** the answer is 403 `origin_rejected`

#### Scenario: Missing Host
- **WHEN** a client on the access point sends a GET with no Host header
- **THEN** the answer is 403 `origin_rejected`

### Requirement: Connectivity probes are never answered as a working connection
The connectivity-probe paths SHALL be `/generate_204`, `/gen_204`, `/hotspot-detect.html`, `/library/test/success.html`, `/connecttest.txt` and `/ncsi.txt`. Under a foreign Host through the provisioning access point, Nova SHALL answer them only with the redirect to `http://192.168.4.1/?portal`, never with the reply a working connection gives.

#### Scenario: Phone probe
- **WHEN** a phone on the access point requests `http://connectivitycheck.gstatic.com/generate_204`
- **THEN** the answer is 302 to `http://192.168.4.1/?portal` with an empty body, and the connection is closed

#### Scenario: Apple probe
- **WHEN** a phone on the access point requests `/hotspot-detect.html` with Host `captive.apple.com`
- **THEN** the answer is 302 to `http://192.168.4.1/?portal` with an empty body
