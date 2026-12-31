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
| A14 | P-384 costs 142,112 B more with the `p384` crate, **7,852 B** with a verification of our own that shares the multiplication of RSA, SHA-384 included. RSA alone: 5,100 B | study §2; `crates/tls-verify` compiled for the ESP32 |
| A15 | An asynchronous read of `embedded-tls` dropped in the middle of a record header loses bytes: it must not be cancelled | `record_reader.rs`, `next_record_header` |
| A18 | That verification makes 6,328 multiplications of 384 bits, roughly 0.2 s on the ESP32 by counting instructions | host; the time is an estimate |
| A19 | `embedded-tls` offers P-384 signatures in every build, and OpenSSL sends a P-256 certificate signed by a P-384 authority | `config.rs`, `TlsConfig::new`; `openssl s_server` |
| A20 | `embedded-tls` 0.19.0 accepts a server that sends no certificate: the verifier is never called, and a test server received the password | hostile server, host; `connection.rs`, `process_server_verify` |
| A21 | Two of its `panic` paths can be reached from the network, one before any authentication, the other by a record in clear injected into an open session. A panic resets the charger. A `close_notify` in clear is taken as a proper close | same; `connection.rs:62`, `decrypted_read_handler.rs:60` |
| A22 | A forged chain of 4 intermediates made `rustls-webpki` check 65 signatures in one call | same; `verify_cert.rs`, `Budget` |
| A16 | Time of each cryptographic step on the ESP32 | **unverified**, probe 0.2 |
| A17 | Real stack and heap peak on the board | **unverified**, probe 0.2 |

## Decisions

### D1. Our verifier on `rustls-webpki`, and our own copy of the protocol

The certificates are ours to check. `rustls-webpki` is the validator of rustls: paths, constraints, critical extensions, usage, names. It borrows the certificates where they were received, so the chain is never copied. Only the server's public key (at most 540 B) is kept until the signature of the handshake is checked.

**`embedded-tls` cannot be used as published** (A20 to A22). `crates/tls-client` is a reduced copy of version 0.19.0 (Apache-2.0, origin and changes stated in the crate): client, TLS 1.3, asynchronous, our one cipher and curve. What Nova does not use is removed: blocking API, early data and shared keys, client certificates, its own verifiers. What changes:

- the messages come in one order only: EncryptedExtensions, Certificate, CertificateVerify, Finished. Anything missing, repeated or out of order ends the connection, and so does a certificate request;
- after ServerHello, a record in clear is refused, except ChangeCipherSpec during the handshake;
- no input can panic: an empty record and an unexpected message are errors;
- the verifier is asynchronous (D1b), and the connection opens only if it says that the server is proven;
- each opening draws its own random bytes, and fails if the generator is not ready: the same bytes used twice would let a recorded server be replayed;
- no call loses or repeats a byte when it is dropped (A15 no longer holds in this copy);
- Nova offers only the signatures it can check, and sends no server name when the host is an address.

A server that asks for a client certificate is refused, even when it would do without: brokers do not ask by default.

*Rejected*: the published crate with checks around it (a panic cannot be caught); the verifier of `embedded-tls` (A4); `mbedtls-rs`, 385,264 B measured in M0; checking no certificate at all because an image has its own checksum: it would not protect an MQTT password.

### D1b. One signature at a time

`rustls-webpki` checks a whole chain in one call, up to 100 signatures (A22), and gives no way to stop in between. Our signature algorithms therefore do not compute inside that call:

1. The path is walked. At the first signature not yet checked, the algorithm notes the work (key, hash of the message, signature) and answers "invalid", so the walk ends.
2. The verifier computes that one signature outside of the walk, keeps its result, and lets the other tasks run.
3. The walk starts again, and finds the kept results.

After 5 signatures of certificates (4 intermediates and the server) the connection is refused. The proof of the server's key is one more. The walk without signatures is short, so the longest step is one signature. The work noted is the addresses of the bytes, which do not move meanwhile: about 200 B with the results kept.

*Rejected*: a separate low-priority thread. It needs a stack of about 12 KB from the heap during the handshake.

### D2. RSA and P-384: verification only, in `tls-verify`

About 140 lines: PKCS#1 v1.5 and PSS with SHA-256, keys of 2,048 to 4,096 bits, exponent 65537 only. It handles public values only, so it needs no protection against timing. The `rsa` crate brings signing, key generation and a general big-number library.

P-384 is about 290 lines more on the same multiplication (A14): signature in DER, point on the curve, both products in one pass. P-256 stays with the `p256` crate, which the key exchange needs anyway.

Code of our own in this place is a risk. It is held by the published Wycheproof vectors, a comparison with the `rsa` and `p384` crates on random keys and damaged signatures (dependencies of the tests only), and one review of its own.

### D3. One profile

TLS 1.3, `TLS_AES_128_GCM_SHA256`, key exchange on P-256, certificates signed by RSA (SHA-256, 384 or 512) or by ECDSA on P-256 or P-384 (SHA-256 or 384); the server proves its own key with RSA-PSS SHA-256, P-256 with SHA-256 or P-384 with SHA-384. An authority made on P-384 with the default options of OpenSSL signs with SHA-256, hence the pairs. The cipher and the curve of the exchange are the ones every TLS 1.3 server must support. P-384 serves certificates only.

### D4. Buffers

| For one connection | Bytes |
|---|---:|
| Reception | 6,144 |
| Emission | 1,024 |
| Connection, verifier and future, during the handshake | about 3,000, to be measured with the real socket |
| TCP, 2,048 + 1,024 | 3,072 |
| **Total** | **about 13,300** |

The study needed 39,688 B. A use must then keep the records small: the update asks for ranges, MQTT 5 announces 512 B. A larger record ends the connection with an error, never with a write out of the buffer.

Nova does not ask for small records (A9). A broker that did obey would split its certificate, which cannot be read (A8).

Memory is taken when a connection opens, each allocation refused rather than going under the HTTP heap floor of 32,768 B, and freed when it ends.

### D5. Stack

The handshake is always polled through `Pin<Box<dyn Future>>` (A11). Static analysis then gives, for the deepest path: 2,768 (executor) + 2,160 + 992 + 4,000 (verifier) + 2,160 (chain of three) + 304 + 4,384 (RSA) = 16,768 B, without the executor's own caller and the interrupts. P-384 needs about 6,000 B instead of 4,384, so about 18,400 B; D1b takes the signature out from under the walk, so less in fact. Measured again on the final code. The limit stays 24,576 B used. `verify_certificate` alone can be made smaller if the board says so.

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
| | No certificate, messages missing or out of order, record in clear, empty record | `tls_handshake`, closed before any application data |
| | More than 5 signatures to check | `tls_certificate`, closed |
| | Server silent | Ended after 15 s |
| | Station lost, factory reset, update | Future dropped, socket aborted, memory freed |
| Exchange | Record larger than the buffer, key update | Connection ended with an error |
| | Connection cut without a proper close | An error, never the normal end of a transfer |
| Any | Restart or power cut | Nothing is stored: nothing to repair |
| Cryptographic step | Long computation on core 0 | Bounded by the requirement; measured in 0.2 |

## Risks

- **Time on the processor (A16, A18).** Core 0 also stores settings. With D1b the longest step is one signature, about 0.2 s for P-384 by estimate. The key exchange on P-256 is another. If one step keeps it more than 500 ms on the board, that computation is cut in parts.
- **The protocol copy is ours to maintain.** It is small, and has a hostile server among its tests (1.5), one that encrypts correctly: random bytes alone never pass the decryption. Fixes published by `embedded-tls` are read at each release of Nova.
- **Two versions of SHA-256** in the image, as `embedded-tls` uses the older one. Accepted; included in A1.
