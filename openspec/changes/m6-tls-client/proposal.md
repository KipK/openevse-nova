# Proposal

## Why

Nova cannot open an encrypted connection. It needs one to fetch its updates from GitHub (`m6-github-update`) and to reach an MQTT broker over TLS (`m6-mqtt-tls`). The ESP32 boards have little memory left for it, on 4 MB and 16 MB alike, so the client is chosen, measured and bounded once, before its two uses.

## What Changes

- One outgoing TLS 1.3 client for the whole firmware, built on `embedded-tls`, with a certificate check of our own on `rustls-webpki` and a small RSA verification.
- The server is always checked: chain, dates, name. There is no option to skip it.
- 6 KB of reception instead of 16 KB, one connection at a time, and no TLS memory held while no connection is open.
- The size limits of the images follow: the release image now includes TLS.
- Nothing visible to the user yet: a test route opens a connection, for the emulator and the bench.

## What the probes of 2026-12-31 changed

The study `plans/2026-12-27-tls-github-ota.md` is the starting point. Measured since:

| | Study, 27 December | Now |
|---|---|---|
| Flash of the client with RSA | 208,464 B | 120,928 B |
| Reception buffer | 16,640 B | 6,144 B |
| Deepest stack path, static analysis | 32,096 B | about 16,800 B |
| Chain of `github.com` | Sectigo, P-256 usable | Let's Encrypt, P-384 needed |

The last line ends the study's main option (a P-256 anchor for `github.com`). `m6-github-update` avoids that host.

## Capabilities

### New Capabilities

- `tls-client`: what Nova accepts from a server, what a connection may cost, and what it may never delay.

### Modified Capabilities

- `firmware-runtime`: size limits of the images, now with TLS.

## Impact

New crate `crates/tls-verify`, one firmware module, `firmware/esp32/build.sh`. New dependencies: `embedded-tls`, `rustls-webpki`, `rustls-pki-types`, `p256`. The work stays on the branch `m6-tls` until v1 is published.

## Out of scope

- The two uses, each in its own change.
- HTTPS for Nova's own page, see design D9.
- TLS 1.2, P-384 and Ed25519, client certificates, session resumption, OCPP.
