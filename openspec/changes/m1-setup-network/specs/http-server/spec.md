# Spec Delta

## MODIFIED Requirements

### Requirement: Embedded UI assets carry security and cache headers
Static UI assets SHALL be served from the firmware image, pre-compressed, with `Content-Encoding: gzip`. Every UI response SHALL carry `Content-Security-Policy: frame-ancestors 'none'`. Every asset SHALL be served with `Cache-Control: no-cache` and an `ETag` derived from its content, and SHALL answer 304 to a matching `If-None-Match`. UI routes SHALL apply the same Host check as the API, except that a GET or HEAD received through the provisioning access point with a Host that is not allowed is answered as a captive portal (requirement "The access point sends foreign hosts to the setup page").

#### Scenario: UI shell
- **WHEN** a browser requests `/` under an allowed host name
- **THEN** the answer is 200 with gzip encoding, `frame-ancestors 'none'`, `no-cache` and an `ETag`

#### Scenario: Revalidation
- **WHEN** the browser requests `/` again with the `ETag` it received
- **THEN** the answer is 304 without a body

#### Scenario: Rebinding host on the UI
- **WHEN** `/` is requested through the station interface with a Host header that is not an allowed name
- **THEN** the answer is 403 `origin_rejected`

#### Scenario: Foreign host on the UI through the access point
- **WHEN** `/` is requested through the provisioning access point with a Host header that is not an allowed name
- **THEN** the answer is a redirect to `http://192.168.4.1/` with an empty body

## ADDED Requirements

### Requirement: The access point sends foreign hosts to the setup page
Through the provisioning access point, a GET or HEAD with a present Host that is not allowed, for a path outside `/api/` and `/debug/`, SHALL get a 302 to `http://192.168.4.1/`, or to `http://192.168.4.1/?portal` for a connectivity-probe path. The answer SHALL have an empty body and `Cache-Control: no-store`, and SHALL close the connection. Any other request with a Host that is not allowed SHALL keep its 403.

#### Scenario: Phone probe before release
- **WHEN** a phone on the access point that has not released the portal requests `http://connectivitycheck.gstatic.com/generate_204`
- **THEN** the answer is 302 to `http://192.168.4.1/?portal` with an empty body, and the connection is closed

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

### Requirement: Connectivity probes pass for a released client
For a client of the access point that has released the portal, Nova SHALL answer a probe with the reply its OS expects from a working connection:
- 204 for `/generate_204` and `/gen_204`;
- Apple's success page for `/hotspot-detect.html` and `/library/test/success.html`;
- `Microsoft Connect Test` for `/connecttest.txt`;
- `Microsoft NCSI` for `/ncsi.txt`.

Nova SHALL forget every release when the access point stops or has no client left.

#### Scenario: Android probe after release
- **WHEN** a phone that released the portal requests `/generate_204` with a foreign Host
- **THEN** the answer is 204 with an empty body

#### Scenario: Apple probe after release
- **WHEN** a phone that released the portal requests `/hotspot-detect.html` with Host `captive.apple.com`
- **THEN** the answer is 200 with a body whose title and body text are `Success`

#### Scenario: Another phone not released
- **WHEN** phone A released the portal and phone B, with another lease, requests `/generate_204` with a foreign Host
- **THEN** phone B gets the redirect

#### Scenario: Released phone requests another foreign page
- **WHEN** a phone that released the portal requests `http://example.com/` through the access point
- **THEN** the answer is the redirect to `http://192.168.4.1/`

#### Scenario: Access point restarted
- **WHEN** the access point stops and comes up again, and a phone that had released the portal probes again
- **THEN** it gets the redirect
