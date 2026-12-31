# Proposal

## Why

Nova sends its MQTT password and its data in clear on the network. Some brokers, all those on the Internet and some at home, accept encrypted connections only.

## What Changes

- The MQTT page gets an "Encrypted connection (TLS)" option, off by default. The usual port becomes 8883 when it is turned on.
- The broker is verified, by one of two ways: a certificate of a known authority (Let's Encrypt, RSA), or the certificate that the user gives, that of their own authority or of the broker itself.
- That certificate is kept on the charger, across updates.
- A failed encrypted connection never falls back to a clear one.
- Turning the option off, or changing the broker, asks for the MQTT password again.

## Capabilities

### Modified Capabilities

- `mqtt`: encrypted connection and trusted certificate.
- `config`: storage of the option and of the certificate, factory reset.
- `local-api`: the option, the certificate route, three connection errors.
- `web-ui`: the option, the certificate, the errors.
- `firmware-runtime`: free heap with an encrypted session.

## Impact

`crates/config`, `crates/nvs-map`, `crates/api`, `firmware/esp32/src/mqtt.rs`, web UI, `api/openapi.yaml`, `api/mqtt.md`, both guides. Needs `m6-tls-client`. Estimate: 6 to 12 KB of flash; about 9 KB of heap while an encrypted session is open, nothing while the option is off.

## Safety impact

Load shedding and solar read their measurements over MQTT. An encrypted session that fails is a lost session: the existing expiry and fallbacks act. A longer reconnection must not hold up control. `safety-reviewer` checks the session and the storage.

## Decided by the owner (2026-12-31)

**Free memory**: with the option on, about 65 KB stay free with one page open, against 75 KB today. The rule asks for 72 KB. It becomes 64 KB with the option on, and stays 72 KB otherwise.

## Out of scope

- A certificate or key for the charger itself (client authentication).
- P-384 and TLS 1.2 brokers, see `m6-tls-client`.
- A connection that accepts any certificate.
- Encryption of the local page.
