# Design

## Context

Decided by the owner and not reopened: TLS 1.3 only with `embedded-tls` (2026-12-19), 150,000 B of flash kept for TLS (2026-12-25), HTTPS for the local page postponed (2026-12-27). Asked on 2026-12-31: the lightest footprint in flash and RAM.

Crates touched: new `crates/tls-verify` (`no_std`, tested on the host), `firmware/esp32`.

## Facts

Probe sources are kept in `.local/probes/m6-tls-2026-12-31/`. "Host" means a PC against the real servers; "link" means a real `release esp32` image of `9046623d`, built and never run.

| # | Fact | Evidence |
|---|---|---|
| A1 | `release esp32` is 1,408,208 B without TLS, 1,529,136 B with this client linked in: **+120,928 B** | link |
| A2 | The client adds 544 B of static RAM. The release image has 32 B left over its stack floor, so the heap must give them | link; linker refusal seen |
| A3 | `embedded-tls` 0.19.0 takes a verifier from outside (`TlsVerifier`), which receives the certificates as slices of the reception buffer | `config.rs:70–92`, `handshake/certificate.rs` |
| A4 | Its own verifier walks the whole chain from one authority, falls back to the common name and copies the chain. The study measured 32,096 B of stack with it | study §1 and §3 |
| A5 | `rustls-webpki` 0.103.17 builds without `std` and takes our signature algorithms. It refused a wrong name, an expired and a not yet valid certificate, an unknown authority and an unsupported signature | host |
| A6 | A reception buffer of 4,608 B is enough for GitHub Pages, 4,096 B is not (`InsufficientSpace`). Largest handshake record: 4,159 B | host |
| A7 | A server sends records of up to 16,401 B for a long answer, and of 4,113 B for a range of 4,096 B | host |
| A8 | `embedded-tls` does not put a certificate message back together when it is split over several records: the connection fails | host, `openssl s_server -max_send_frag 1024` |
| A9 | GitHub's servers ignore the TLS extension that asks for smaller records | host, `-maxfraglen 4096` |
| A10 | A P-256 broker certificate, an RSA 2048 one reached by IP address, and an RSA 4096 chain are accepted in 6,144 B | host, local `openssl s_server` |
| A11 | Inlined in the MQTT task, the handshake gives a frame of 21,504 B. Behind a `dyn Future`, 2,160 B | link |
| A12 | A key update from the server is not supported: the connection ends | `handshake/mod.rs:231–235` |
| A13 | The boxed future of a connection is 3,520 B, the 1,272 B of `TlsConnection` included | link, DWARF |
| A14 | P-384 costs 142,112 B more with the `p384` crate, **6,919 B** with a verification of our own that shares the multiplication of RSA, SHA-384 included | study §2; `.local/probes/m6-p384-2026-12-31/`, compiled for the ESP32 |
| A15 | An asynchronous read of `embedded-tls` dropped in the middle of a record header loses bytes: it must not be cancelled | `record_reader.rs`, `next_record_header` |
| A18 | That verification accepted 150 OpenSSL signatures and refused 300 damaged ones. It makes 8,249 multiplications of 384 bits, roughly 0.5 s on the ESP32 by counting instructions | host; the time is an estimate |
| A19 | `embedded-tls` offers P-384 signatures in every build, and OpenSSL sends a P-256 certificate signed by a P-384 authority | `config.rs`, `TlsConfig::new`; `openssl s_server` |
| A16 | Time of each cryptographic step on the ESP32 | **unverified**, probe 0.2 |
| A17 | Real stack and heap peak on the board | **unverified**, probe 0.2 |

## Decisions

### D1. Our verifier, on `rustls-webpki`

`embedded-tls` keeps the protocol; the certificates are ours to check. `rustls-webpki` is the validator of rustls: paths, constraints, critical extensions, usage, names. It borrows the certificates where they were received, so the chain is never copied. Only the server's public key (at most 540 B) is kept until the signature of the handshake is checked.

*Rejected*: the verifier of `embedded-tls` (A4); `mbedtls-rs`, 385,264 B measured in M0; checking no certificate at all because an image has its own checksum: it would not protect an MQTT password.

### D2. RSA and P-384: verification only, in `tls-verify`

About 100 lines: PKCS#1 v1.5 and PSS with SHA-256, keys of 2,048 to 4,096 bits, exponent 65537 only. It handles public values only, so it needs no protection against timing. The `rsa` crate brings signing, key generation and a general big-number library.

P-384 is about 100 lines more on the same multiplication (A14): signature in DER, point on the curve, both products in one pass. P-256 stays with the `p256` crate, which the key exchange needs anyway.

Code of our own in this place is a risk. It is held by the published Wycheproof vectors, a comparison with the `rsa` and `p384` crates on random keys and damaged signatures (dependencies of the tests only), and one review of its own.

### D3. One profile

TLS 1.3, `TLS_AES_128_GCM_SHA256`, key exchange on P-256, signatures RSA or ECDSA P-256 with SHA-256, or ECDSA P-384 with SHA-384. The cipher and the curve of the exchange are the ones every TLS 1.3 server must support. P-384 serves certificates only.

### D4. Buffers

| For one connection | Bytes |
|---|---:|
| Reception | 6,144 |
| Emission | 1,024 |
| Future, with the connection and the server's key | 3,520 |
| TCP, 2,048 + 1,024 | 3,072 |
| **Total** | **13,760** |

The study needed 39,688 B. A use must then keep the records small: the update asks for ranges, MQTT 5 announces 512 B. A larger record ends the connection with an error, never with a write out of the buffer.

Nova does not ask for small records (A9). A broker that did obey would split its certificate, which cannot be read (A8).

Memory is taken when a connection opens, each allocation refused rather than going under the HTTP heap floor of 32,768 B, and freed when it ends.

### D5. Stack

The handshake is always polled through `Pin<Box<dyn Future>>` (A11). Static analysis then gives, for the deepest path: 2,768 (executor) + 2,160 + 992 + 4,000 (verifier) + 2,160 (chain of three) + 304 + 4,384 (RSA) = 16,768 B, without the executor's own caller and the interrupts. The limit stays 24,576 B used. `verify_certificate` alone can be made smaller if the board says so.

### D6. Known authorities

The image holds the subject and the public key of the four Let's Encrypt roots: ISRG Root X1 and Root YR (RSA), ISRG Root X2 and Root YE (P-384), about 1,700 B. GitHub's chain goes through Root YR to X1 today, and still passes when Let's Encrypt stops sending the copy signed by X1. They cover GitHub Pages and `github.com` today, and brokers with a Let's Encrypt certificate, RSA or ECDSA.

They are in the image and not in the data partition, unlike the direction of 2026-12-19: they need no first import, no storage format, and an update renews them. A certificate chosen by the user does go to the data partition, as decided (`m6-mqtt-tls`).

The dates of these authorities are not checked, as `rustls-webpki` does for any trusted authority.

If GitHub leaves Let's Encrypt, the remote update stops working and says so. Sending a file from the browser still works.

### D7. One connection at a time

A lock with one owner. The update takes it from MQTT, which already gives its memory up for an update.

### D8. The time

Dates are checked against Nova's clock. Without a clock, no server is accepted on its dates and the error is `clock_not_set`. The clock comes from the network and is not proof against an attacker on the path; a wrong date alone never makes a wrong name or a wrong signature pass.

### D9. HTTPS for Nova's own page: not in this milestone

| | |
|---|---|
| Engine | `embedded-tls` is a client only. **This is what is missing**: a small server engine without `std` |
| RAM | A browser opens several connections. The study counted 40 to 50 KB for one page, with 16 KB of reception each; upstream grows that buffer on demand, and its requests are small. The real need is unknown until an engine is chosen |
| 16 MB boards | Only the flash is larger. The RAM is the same (audit, board table), so they are no easier |
| Certificate | A browser warns about a certificate it does not know. Each charger would need its own name and certificate |

Upstream has it on the same chip, off by default, with about 45 KB of free heap on its display build. It is therefore not impossible here: a study of its own, after the two uses. Until then a reverse proxy gives HTTPS, and Nova already works behind one.

### D10. Size limits

The release image includes TLS from now on, with the limit already set for it, 1,572,864 B. The separate limit without TLS goes away. About 36,000 B are left for both uses, P-384 counted.

`test esp32s3` was 1,459,408 B on 2026-12-30; with TLS it would pass its limit of 1,572,864 B. That image is never shipped: its limit becomes 1,769,472 B, 90 % of the slot.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Opening | Not enough memory | `no_memory`, what was taken is freed, the caller tries later |
| | No clock | `clock_not_set`, no connection |
| | Another connection is open | Refused at once, or waits for MQTT to give up its own |
| Handshake | Wrong name, date, authority or signature | `tls_certificate`, closed before any application data |
| | Chain too long or split | `tls_certificate` or `tls_handshake`, closed |
| | Server silent | Ended after 15 s |
| | Station lost, factory reset, update | Future dropped, socket aborted, memory freed |
| Exchange | Record larger than the buffer, key update | Connection ended with an error |
| | Connection cut without a proper close | An error, never the normal end of a transfer |
| Any | Restart or power cut | Nothing is stored: nothing to repair |
| Cryptographic step | Long computation on core 0 | Bounded by the requirement; measured in 0.2 |

## Risks

- **Time on the processor (A16, A18).** Core 0 also stores settings. One P-384 signature is near the 500 ms bound, and a Let's Encrypt ECDSA chain has two or three. A signature check is one call that cannot be cut. If one step keeps it more than 500 ms, the handshake moves to its own low-priority thread, with a stack taken from the heap for that time. Decided on the result of 0.2, before group 2.
- **`embedded-tls` is young.** Version pinned. Its entry points get the malformed records of task 1.5.
- **Two versions of SHA-256** in the image, as `embedded-tls` uses the older one. Accepted; included in A1.
