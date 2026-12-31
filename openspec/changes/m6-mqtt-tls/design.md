# Design

## Context

Crates touched: `config` (option, validation), `nvs-map` (certificate sectors), `api` (resource, errors), `firmware/esp32` (session). The connection itself is `m6-tls-client`; its facts A1 to A17 apply.

## Facts

| # | Fact | Evidence |
|---|---|---|
| C1 | A record holds at most 560 B, and the MQTT record can already be near it. A certificate does not fit | `m5-overrun-signal` task 0.2; `session-history` design |
| C2 | The history uses the first 8 KiB of the 128 KiB data partition; the rest is free | `nvs-map/src/history.rs` |
| C3 | The session runs `poll()` in a `select` and drops it when a publish is due | `firmware/esp32/src/mqtt.rs:886, 961` |
| C4 | Dropping a TLS read loses bytes with `embedded-tls` 0.19.0, and nothing with its next version (`m6-tls-client` A15, A25). `poll()` of `minimq` can be dropped when the read under it can | `crates/tls-client`, tests; `firmware/esp32/src/mqtt.rs`, "Cancellation"; both together **unverified**, 0.1 |
| C5 | `minimq` costs 28,896 B; built twice, for a clear and an encrypted connection, it could cost that twice | `firmware/esp32/Cargo.toml` |
| C6 | `rustls-webpki` refuses a self-signed certificate used by the broker itself (`CaUsedAsEndEntity`). This is what one `openssl req -x509` command makes | host probe |
| C7 | Private authorities with P-256, RSA 2048 and RSA 4096 keys are accepted, by name or by address | host probe, A10 |
| C8 | Free heap on the classic board with MQTT and one page: 75,312 B | `m3-vehicle-data` design, 2026-12-26 |
| C9 | A broker's data records stay small. The 512 B announced in MQTT 5 bounds a packet, not a record: a broker may put a burst of retained messages in one | **unverified**, probe 0.2 with a burst of retained messages |

## Decisions

### D1. Which certificate is trusted

| Stored | Trusted |
|---|---|
| Nothing | The authorities in the image (`m6-tls-client` D6) |
| A certificate | That one alone: as an authority, or as the exact certificate of the broker |

The exact match answers C6: the broker presents the very certificate that the user gave and proves that it holds the key. Its name and dates are not checked then, and no clock is needed, which also serves a house without Internet. Any other certificate goes through the full check.

*Rejected*: "accept any certificate", which protects a password from nobody who can answer in place of the broker; trusting the first certificate seen, which breaks at each renewal.

### D2. Storage of the certificate

Sectors 2 and 3 of the data partition, after the history. One certificate of at most 2,048 B in DER, with a format number, a length, a sequence number and a CRC. A new one goes to the other sector and is read back; the old one is erased after. A power cut leaves one of the two. Sector writes follow the rules of the history: one flash call per step, settings first, range checked before each call.

It is read into memory only while a connection opens.

*Rejected*: the settings partition (C1); a file system.

### D3. Settings

`tls`, one optional entry of the MQTT record. Absent means off, so nothing changes at the update. The certificate has its own route because of its size, and is sent as DER: the page turns a PEM file into DER, so the charger needs no text decoder.

### D4. The password is never sent in clear by surprise

- No fallback to a clear connection.
- Turning `tls` off with a password stored asks for the password, like a change of host.
- Storing or removing the certificate asks for an installer session, even while the MQTT page is open: with a certificate of their own, someone on the network could take the place of the broker and receive the password.

### D5. The session

One type of connection with two cases, clear and encrypted, so `minimq` is built once (C5).

The loop stays as it is: `poll()` in a `select`, dropped when a publish is due. This needs the next published version of `embedded-tls`, whose reads can be dropped (C3, C4), so the encrypted session is written after `m6-tls-client` 1.8. Nova is not published with TLS before that version anyway.

*Rejected* (review of 2026-12-31): to wait for data on the socket, then run `poll()` to its end. Two messages in one record leave the second one in TLS while the socket is empty, and a record without data leaves `poll()` waiting: both need more code of our own around the library.

The end of a session keeps its order: `offline`, disconnect, abort, within the existing second. No TLS close: the broker has the DISCONNECT.

The session goes on owning its socket. With the option on, `tls::Memory` replaces its two TCP buffers, and it runs `tls::handshake` between the TCP connection and the CONNECT (`m6-tls-client` D7). `held_bytes()` reads 0 only once that memory is freed, as today.

### D6. Memory

| | Bytes |
|---|---:|
| Reception and emission of TLS | 7,168 |
| State of the connection | 1,296 |
| More TCP reception, 1,024 to 2,048 | 1,024 |
| **While connected** | **9,488** |
| More, during the handshake: its box, the stored certificate | 3,824 at most |

From C8 and the static RAM of A2, about 65,000 B would stay free with one page open. `m6-ap-memory` gives about 15,000 B back while the access point is off: about 80,000 B, above the limit of 73,728 B, which therefore stays. The owner accepted 65,536 B if the board shows less (2026-12-31). An update frees all of it first, as today.

MQTT holds this memory for as long as it is connected. It therefore takes it only if the HTTP floor, `CACHE_HTTP_HEADROOM` and the blocks of the access point (`m6-ap-memory`) stay free beside it: a page can then always be opened to give an Off, and the access point can always start.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Settings | Power cut while the certificate is written | The old or the new one, never a mix |
| | Both sectors unreadable | As without a certificate, warning `mqtt_certificate_unreadable`, no connection while the option is on |
| | Write error | 503, the old one stays |
| Connection | Certificate refused | `tls_certificate`, next try after 60 s |
| | TLS 1.2 broker, no common algorithm | `tls_handshake`, next try after 60 s |
| | Server silent (`timeout`), clear port with the option on, or the reverse | An error, usual delay: 2 s doubling to 60 s, back to 2 s only after a session of 60 s |
| | Handshake accepted, then closed by the broker | The same: never faster than the usual delay, since each opening may delay an Off |
| | No clock | `clock_not_set`, tried again when the clock is set |
| | Not enough memory, or `busy` | `no_memory`, usual delay |
| | Badge reader in a transfer, or an Off, during the handshake | As in `m6-tls-client` D7 and D1b |
| Session | Record above 6,144 B (`InsufficientSpace`) | Session ended, counted as oversized, usual delay |
| | Broker certificate renewed, exact match stored | `tls_certificate` until the new one is given. The guide advises to give the authority |
| | Update, factory reset, network lost | As today: dropped and freed |
| Readings | Any end of session | They keep their time and expire; load shedding uses its fallback |
| Update to this version | Option absent | Clear connection as before |
| Automatic return to the previous version | Option already turned on | Not possible before the new version is confirmed: settings are refused until then |
