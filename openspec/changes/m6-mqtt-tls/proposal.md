# Proposal

## Why

Nova sends its MQTT password and its data in clear on the network. Some brokers, all those on the Internet and some at home, accept encrypted connections only.

## What Changes

- The MQTT page gets an "Encrypted connection (TLS)" option, off by default. The usual port becomes 8883 when it is turned on.
- The broker is verified, by one of two ways: a certificate of a known authority (Let's Encrypt), or the certificate that the user gives, that of their own authority or of the broker itself.
- That certificate is kept on the charger, across updates. Power lost while it is replaced may lose it: the user sends it again.
- A failed encrypted connection never falls back to a clear one.
- Turning the option off, or changing the broker, asks for the MQTT password again.

## Capabilities

### Modified Capabilities

- `mqtt`: encrypted connection, trusted certificate, waits, time to free the memory for an update.
- `config`: storage of the option and of the certificate, factory reset.
- `local-api`: the option, the certificate route, three connection errors.
- `api-auth`: the certificate route always needs a session.
- `session-history`: the data partition is shared.
- `web-ui`: the option, the certificate, the errors.
- `firmware-runtime`: the free heap limit also holds with an encrypted session.

## Impact

`crates/config`, `crates/nvs-map`, `crates/api`, `crates/tls-client`, `firmware/esp32`, web UI, `api/openapi.yaml`, `api/mqtt.md`, both guides. Needs `m6-ap-memory` and `m6-tls-client`, its next version of `embedded-tls` included. Estimate: 6 to 12 KB of flash, of the 24,016 B left; 9,488 B of heap while an encrypted session is open, nothing while the option is off.

## Safety impact

Load shedding and solar read their measurements over MQTT. An encrypted session that fails is a lost session: the existing expiry and fallbacks act. Opening one keeps core 0 up to 932 ms in one go, and an Off is then stored within 2,000 ms (`m6-tls-client` D1b). `safety-reviewer` checks the session and the storage.

## Decided by the owner (2026-12-31)

**Free memory**: the rule of 72 KB (73,728 B) holds with the option on too, thanks to the memory freed by `m6-ap-memory`. If a board shows less, the owner accepts 64 KB (65,536 B) with the option on.

## Out of scope

- A certificate or key for the charger itself (client authentication).
- TLS 1.2 brokers, see `m6-tls-client`.
- A connection that accepts any certificate.
- Encryption of the local page.
