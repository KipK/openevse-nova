# Design

## Context

Decided by the owner and not reopened: TLS 1.3 only with `embedded-tls` (2026-12-19), 150,000 B of flash kept for TLS (2026-12-25), HTTPS for the local page postponed (2026-12-27). Asked on 2026-12-31: the lightest footprint in flash and RAM.

Crates touched: new `crates/tls-verify` and `crates/tls-client` (`no_std`, tested on the host), `firmware/esp32`.

## Facts

Probe sources are kept in `.local/probes/m6-tls-2026-12-31/`. "Host" means a PC against the real servers; "link" means a real `release esp32` image of `9046623d`, built and never run.

| # | Fact | Evidence |
|---|---|---|
| A1 | `release esp32` is 1,408,208 B without TLS, 1,529,136 B with this client linked in: **+120,928 B** | link |
| A2 | The client adds static RAM: 544 B in a first link; 912 B on `test esp32` with `tls.rs` and the test route (2.1, the figures of `heap.rs`). Of these, 400 B are constants of the crypto libraries and about 340 B switch tables (`webpki`, `embedded-tls`, `tls-client`), which esp-hal links into DRAM, and 168 B the futures of the HTTP tasks. The release image has 32 B left over its stack floor, so the heap must give them | link; linker refusal seen; map files |
| A3 | `embedded-tls` 0.19.0 takes a verifier from outside (`TlsVerifier`), which receives the certificates as slices of the reception buffer | `config.rs:70–92`, `handshake/certificate.rs` |
| A4 | Its own verifier walks the whole chain from one authority, falls back to the common name and copies the chain. The study measured 32,096 B of stack with it | study §1 and §3 |
| A5 | `rustls-webpki` 0.103.17 builds without `std` and takes our signature algorithms. It refused a wrong name, an expired and a not yet valid certificate, an unknown authority and an unsupported signature | host |
| A6 | A reception buffer of 4,608 B is enough for GitHub Pages, 4,096 B is not (`InsufficientSpace`). Largest handshake record: 4,159 B | host |
| A7 | A server sends records of up to 16,401 B for a long answer, and of 4,113 B for a range of 4,096 B | host |
| A8 | `embedded-tls` does not put a certificate message back together when it is split over several records: the connection fails | host, `openssl s_server -max_send_frag 1024` |
| A9 | GitHub's servers ignore the TLS extension that asks for smaller records | host, `-maxfraglen 4096` |
| A10 | A P-256 broker certificate, an RSA 2048 one reached by IP address, and an RSA 4096 chain are accepted in 6,144 B | host, local `openssl s_server` |
| A11 | Inlined in the MQTT task, the handshake gives a frame of 21,504 B. Behind a `dyn Future`, 2,160 B. Both on the MQTT path | link |
| A12 | A key update from the server is not supported: the connection ends | `handshake/mod.rs:231–235` |
| A13 | The boxed future of a connection is 3,520 B, the 1,272 B of `TlsConnection` included | link, DWARF |
| A14 | P-384 costs 142,112 B more with the `p384` crate, **7,852 B** with a verification of our own that shares the multiplication of RSA, SHA-384 included. RSA alone: 5,100 B | study §2; `crates/tls-verify` compiled for the ESP32 |
| A15 | An asynchronous read of `embedded-tls` 0.19.0 dropped in the middle of a record header loses bytes: it must not be cancelled | `record_reader.rs`, `next_record_header` |
| A18 | That verification makes 6,328 multiplications of 384 bits, roughly 0.2 s on the ESP32 by counting instructions | host; the time is an estimate |
| A19 | `embedded-tls` offers P-384 signatures in every build, and OpenSSL sends a P-256 certificate signed by a P-384 authority | `config.rs`, `TlsConfig::new`; `openssl s_server` |
| A20 | `embedded-tls` 0.19.0 accepts a server that sends no certificate: the verifier is never called, and a test server received the password | hostile server, host; `connection.rs`, `process_server_verify` |
| A21 | Two of its `panic` paths can be reached from the network, one before any authentication, the other by a record in clear injected into an open session. A panic resets the charger. A `close_notify` in clear is taken as a proper close | same; `connection.rs:62`, `decrypted_read_handler.rs:60` |
| A22 | A forged chain of 4 intermediates made `rustls-webpki` check 65 signatures in one call | same; `verify_cert.rs`, `Budget` |
| A16 | On the 4 MB board (v1.0, one core), three rounds: RSA 2048 35 ms, RSA 4096 136 ms, P-384 268 to 276 ms, P-256 94 ms, P-256 key 88 ms, P-256 exchange 89 ms. Certificates of `github.com`, 3 signatures: 821 to 837 ms in one go; of GitHub Pages, 3 signatures: 308 to 319 ms | board, 2026-12-31, `.local/probes/m6-board-2026-12-31/` |
| A23 | Whole opening on that board, development version `b976b3c` of `embedded-tls` with our signatures: GitHub Pages 0.61 to 0.65 s, `github.com` 1.18 to 1.21 s, no failure in the 36 openings read back (the log had lost 4 of the 40). `test.mosquitto.org:8886` gave no answer in 20 s, so no P-256 broker was timed | same |
| A24 | RAPI frames left every 5,002 ms during these openings, as at rest: the control thread runs before the verification, even with one core | same; no controller was connected |
| A25 | Before the pin of D1: on its `main` (`b976b3c`), `embedded-tls` refuses a server without certificate (#215) and resumes dropped calls (#220). The empty record still panics (#243, open; #228 fixed it and was closed). Nothing of this is published: 0.19.0 is the last version, and the next one waits for `embassy-crypto` (#237) | repository, 2026-12-31 |
| A26 | That `main` links the `rsa` crate as soon as RSA is offered, for client certificates that Nova never sends: the test image grew by about 206,000 B, bench included, against 120,928 B for 0.19.0 | link; #225 proposed the way out and was closed. Measured in the release image on 2027-01-01: 79,200 B more, or 2,416 B with a stub of that crate and drivers that cannot sign (`m6-mqtt-tls` D5) |
| A17 | One connection took 15,296 B of heap with 4,096 B of TCP reception; D4 takes 2,048 B, never tried on a board. The main stack stayed at its earlier peak, 18,220 B, with the handshake in a task of its own | board, same probe, `m6_bench.rs` |
| A27 | The badge reader has no reset line. A transfer needs core 0 several times within 100 ms, and a reader blocked in the middle answers again only after a power cut. Flash writes and steps of PIN hashing wait for it with `quiet()`, 250 ms at most | `src/reader_bus.rs`; that a signature blocks it is deduced, not tried |
| A28 | The station's stack has 12 socket slots, all counted: DNS, DHCP, mDNS, SNTP, MQTT, 7 for HTTP. One more resets the unit | `src/net.rs:33`; `smoltcp` 0.13.1, `socket_set.rs:83` |
| A29 | MQTT gives its memory up on request, at any wait. Its socket is gone before `held_bytes()` reads 0 | `src/mqtt.rs`, `watch`, `attempt` |
| A30 | An update leaves 45,208 B free, 57,496 B when the pause is not proven. This is checked with the work block, and again at the first sector | `src/ota.rs`, `Block::take`, `start` |
| A31 | Storing an Off takes up to 658 ms, 720 ms behind another store. HTTP and storage run on core 0, with one core as with two | L2, `m1-firmware-integration` D7; `src/cores.rs` |
| A32 | The main stack already reaches 22,548 B in the L2 suite, on a path not identified. `rustls-webpki` calls itself once more for each intermediate, 4 at most | `m3-vehicle-data` design; `verify_cert.rs:145` |
| A33 | With the link down, the network stack does not run its own time limits | `m6-ap-memory` D3 |
| A34 | From the emulator, `10.0.2.1` is the test machine. Names of test servers do not resolve there. A request body holds 1,024 B at most, and the `/debug` routes answer without waiting | `tests/l2/mqtt_support.py`; `crates/api/src/guard.rs`; `src/http.rs`, `debug_answer` |

## Decisions

### D1. Our verifier on `rustls-webpki`, on `embedded-tls`

The certificates are ours to check. `rustls-webpki` is the validator of rustls: paths, constraints, critical extensions, usage, names. It borrows the certificates where they were received, so the chain is never copied. Only the server's public key (at most 540 B) is kept until the signature of the handshake is checked.

**Since 2027-01-01 (owner): the owner's fork**, pinned by its commit `4ba4355` of `KipK/embedded-tls`: the `main` of the library (`b976b3c`) and PR #245, nothing else. Tested in 1.8: see the table. Nova goes back to crates.io with the first published version that holds all of it; until then the commit must stay reachable, so the branch `empty-record` is not deleted, nor moved without moving the pin. What the change costs is in A26 and `m6-mqtt-tls` D5. Two small crates come with it and go with it: `rsa-stub`, in the place of the `rsa` crate, and `tls-drivers`, the cryptography that the library now takes from outside, which cannot sign.

No correction is made in the fork alone: what Nova needs goes to the library through the owner.

Before, the protocol was 0.19.0 from crates.io, unchanged:

| Defect of 0.19.0 | With the pin (1.8, 2027-01-01) |
|---|---|
| A server without certificate is accepted (A20) | Refused. Nova keeps its own check: the verifier notes that the server has proven its key, and nothing is sent before that note is read, whatever `open` answers |
| Two panics can be reached from the network (A21) | **Gone**: the connection ends with an error |
| A close notice in clear is believed (A21) | The same. Accepted: it only ends the connection. A file is checked by its length and its SHA-256 |
| A handshake record with nothing in it and a session ticket in clear are passed over (3.1) | The same. Accepted, and written in the spec: neither gives anything to the caller nor changes a key, and a flood of them holds the handshake no longer than its time limit |
| Its offer names signatures Nova does not check | The same. Accepted: such a signature is refused |
| A dropped read loses bytes (A15), a dropped write or flush too | **Gone**: the next call goes on from there. A dropped `open` still ends the connection |

*Rejected*: `mbedtls-rs`, 385,264 B measured in M0; checking no certificate at all because an image has its own checksum: it would not protect an MQTT password; a copy of the library corrected by us alone.

### D1b. Three signatures at most, and what an Off waits for

`rustls-webpki` may check up to 100 signatures in one call (A22), and that call cannot be interrupted. Our algorithms count them: after 3 signatures of certificates they answer "invalid" without computing, and the connection is refused. GitHub Pages and `github.com` need 2 with the four authorities of the image. The third is for a new root signed by one of them.

The other tasks run between two records of the server, never inside one. The control thread runs all the time (A24). Core 0 is kept (A16, added up, not measured):

| Certificates | Core 0 in one go |
|---|---:|
| GitHub Pages: 2 RSA signatures, RSA key | about 0.2 s |
| 3 P-384 signatures | 0.83 s |
| The same, with a P-384 key, all in one record | 1.1 s |

The pause between two records exists during the handshake only. In an open session it would end a `poll()` that the session drops at its first wait, before the socket is read: a message that is there must be read at once (found in 1.8). One poll of a read is bounded without it: it computes at most what the TCP buffer holds, 2,048 B (93 records with nothing in them), and ends with the first data, one record of 6,144 B at most.

Each pause gives a task one turn only, not a whole store. Measured on the 4 MB board on 2026-12-31 (task 4.1, commit 7bbfe66), three P-384 signatures and a store that collects: an Off given at the start of the opening is stored in **2150 to 2277 ms, over the bound each time (10 of 10)**. The store alone takes 852 to 884 ms, not the 658 to 720 of A31. Counting the server's proof among the 3 signatures would not be enough: with two signatures, 1814 to 2050 ms.

So **the handshake waits for a store of the user**: when bytes of the server have arrived, and before anything is computed on them, it waits until no change of the user is due and no store runs, 2000 ms in all for one handshake. An Off given at the start is then stored before the certificates are verified. One given during a computation still waits for its end, 895 ms at worst on the board, then has the core for its store: about 1.75 s. Measured on the board with it (2027-01-01, 82 Offs around a P-384 or RSA opening): **1,773 ms at worst from the arrival of the request at the unit**, about 900 ms at the start of the opening.

From the press on the button it can be longer: when a connection of the browser arrives while core 0 computes, the unit may lose its first packet, which the browser sends again one second later. 22 of the 82 Offs then took 2,000 to 2,116 ms, each with that one packet sent again, and never one without. Nothing in Nova can see a request that has not arrived; a longer reception queue of the Wi-Fi would cost RAM all the time. The bounds of the specs count from the request's arrival, as those of a store without TLS do.

So 1000 ms for the Off does not hold with P-384. **Owner, 2026-12-31**: while an encrypted connection opens, an Off is stored within 2000 ms, and core 0 is kept at most 1200 ms in one go. Exposed: a power cut within these 2 s, after which the former mode comes back. The controller gets the Off about 1.3 s late at worst. During the download of an update the bound is that of a held update, 5000 ms, since the store may run without its hot cache lines; the controller is already held paused (`m6-github-update`, B17).

*Rejected*: two signatures at most (the Off still takes about 1.55 s, and the reserve for a new root is lost).

A verifier that can wait between two signatures needs a change of the library (#194).

### D2. RSA and P-384: verification only, in `tls-verify`

About 140 lines: PKCS#1 v1.5 and PSS with SHA-256, keys of 2,048 to 4,096 bits, exponent 65537 only. It handles public values only, so it needs no protection against timing. The `rsa` crate brings signing, key generation and a general big-number library.

P-384 is about 290 lines more on the same multiplication (A14): signature in DER, point on the curve, both products in one pass. P-256 stays with the `p256` crate, which the key exchange needs anyway.

Code of our own in this place is a risk. It is held by the published Wycheproof vectors, a comparison with the `rsa` and `p384` crates on random keys and damaged signatures (dependencies of the tests only), and one review of its own.

### D3. One profile

TLS 1.3, `TLS_AES_128_GCM_SHA256`, key exchange on P-256, certificates signed by RSA (SHA-256, 384 or 512) or by ECDSA on P-256 or P-384 (SHA-256 or 384); the server proves its own key with RSA-PSS SHA-256, P-256 with SHA-256 or P-384 with SHA-384. An authority made on P-384 with the default options of OpenSSL signs with SHA-256, hence the pairs. The cipher and the curve of the exchange are the ones every TLS 1.3 server must support. P-384 serves certificates only.

### D4. Memory

| For one connection | Bytes |
|---|---:|
| Reception, in one block | 6,144 |
| TCP, 2,048 + 1,024 | 3,072 |
| Emission | 1,024 |
| **`Memory`, for as long as its owner wants** | **10,240** |
| State of the connection, in its owner's future | 1,296 |
| Box of the handshake, freed when it ends (1.8; 1,776 before the pin) | 1,712 |
| **Total** | **13,248** |

The library needs the reception in one block: it is taken first. A use must keep the records small: the update asks for ranges, MQTT 5 announces 512 B. A larger record ends the connection with an error, never with a write out of the buffer. Nova does not ask for small records: GitHub ignores it (A9), and a server that obeys splits a certificate message above the size asked, which cannot be read (A8). For MQTT it is worth it: `m6-mqtt-tls` C9.

Each allocation can be refused, and none goes under the HTTP floor of 32,768 B. What was taken before a refusal is freed.

An update must leave more than that floor (A30). It takes `Memory` first, then its work block, in one step without a wait: the check of the work block then counts both. It keeps `Memory` across its reconnections; only the box of the handshake is taken again, against the HTTP floor, and freed before the next sector.

### D5. Stack

The handshake is polled through `Pin<Box<dyn Future>>`, built in a function that is never inlined, or the compiler could see through it (A11).

| Path | Bytes |
|---|---:|
| MQTT, chain of three, RSA 4096: 2,768 + 2,160 + 992 + 4,000 + 2,160 + 304 + 4,384 | 16,768 |
| The same with P-384 | about 18,400 |
| Update, chain of three up to an RSA 4096 authority | 23,616 |

The limit is 24,576 B used, and other paths already reach 22,548 B (A32). The update's path, added up from the frames of `test esp32` with `tls.rs`, the test route standing for the update (2.1, 2026-12-31, not run on the board):

| Frames | Bytes |
|---|---:|
| Start of the chip to the HTTP task: 144 + 64 | 208 |
| HTTP connection, then the router, in which the update's code is inlined: 1,120 + 48 + 5,456 | 6,624 |
| Boxed handshake, `embedded-tls`, certificate, chain: 1,904 + 1,200 + 1,424 + 1,408 | 5,936 |
| `rustls-webpki`, 1,488 per level, 3 levels | 4,464 |
| RSA: 144 + 48 + 3,424 + 2,656 + 112 | 6,384 |
| **Total** | **23,616** |

960 B under the limit. The HTTP tasks of the access point take 32 B more. Not counted: interrupt frames. A real update changes the router's frame: add it up again in `m6-github-update`. Read on the emulator (3.2) and on the board (4.1).

A certificate signed with a P-256 key takes 1,264 B more than one signed with RSA. No authority of Let's Encrypt has such a key, so the update cannot meet it. A broker's own authority may (`m6-mqtt-tls`). Figure of 0.19.0; the newer one is below.

`rustls-webpki` goes one level deeper for each intermediate that matches: four of them would reach 26,592 B. The verifier therefore gives it only the first two that the server sends, which come in the order of the path. A longer path needs more than 3 signatures and was refused anyway. GitHub's chains need one (22,128 B).

**Added up again with the pin of D1** (1.8, 2027-01-01, `release esp32`; the real download stands in the router):

| Frames | Bytes |
|---|---:|
| Start of the chip to the HTTP task: 144 + 64 | 208 |
| HTTP connection, then the router: 1,104 + 48 + 5,264 | 6,416 |
| Boxed handshake, `embedded-tls`, certificate, chain: 2,384 + 976 + 1,456 + 1,408 | 6,224 |
| `rustls-webpki`, 3 levels | 4,464 |
| P-384, now the deepest: 144 + 48 + 48 + 6,080 | 6,320 |
| **Total** | **23,632** |

The test image: **23,776 B**, its router taking 5,296 B and `Connection::handshake` a frame of its own (112 B). The access point's tasks add 32 B in both, so 23,808 B at most, 768 B under the limit. If the board again reads 544 B more than the sum (`m6-github-update` D5b), about 220 B are left in the test image, 370 B in the release: 4.1 reads it. Added up again after the merge with `m6-language-packs`, where the router's frame is no longer on this path, and with the encrypted session of MQTT (`m6-mqtt-tls` 3.2, 2027-01-02): **21,712 B** for an update (208 + 1,488 + 2,640 + 256 + 112 + 6,224 + 4,464 + 6,320), 20,576 B for a language. Only `/debug/tls` of the test images keeps the router above it: 24,256 B, 32 more from the access point, as before 3.2. RSA takes 4,432 B at most in the place of the last line.

Each algorithm now has its own frame. With the newer `p256`, a P-256 signature takes 7,824 B, and it came on top of the 3,456 B of the two others: a broker's P-256 authority with two intermediates would have gone over the limit. It takes 8,064 B in the place of the last line; `m6-mqtt-tls` D7 adds it up.

### D6. Known authorities

The image holds the subject and the public key of the four Let's Encrypt roots: ISRG Root X1 and Root YR (RSA), ISRG Root X2 and Root YE (P-384), about 1,700 B. GitHub's chain goes through Root YR to X1 today, and still passes when Let's Encrypt stops sending the copy signed by X1. They cover GitHub Pages and `github.com` today, and brokers with a Let's Encrypt certificate, RSA or ECDSA.

They are in the image and not in the data partition, unlike the direction of 2026-12-19: they need no first import, no storage format, and an update renews them. A certificate chosen by the user does go to the data partition, as decided (`m6-mqtt-tls`).

The dates of these authorities are not checked, as `rustls-webpki` does for any trusted authority.

If GitHub leaves Let's Encrypt, the remote update stops working and says so. Sending a file from the browser still works.

### D7. `tls.rs`

One connection at a time. No lock and no wait: MQTT already gives its memory up for an update and stays away until the end (A29). A flag in `Memory` refuses a second one at once with `busy`; it guards the spec, not the two uses. They share one socket slot (A28).

The caller owns the memory, then the socket, then the connection, as `mqtt::attempt` does today. On every exit it ends them in the reverse order.

```rust
/// The buffers of one connection; at most one exists. Kept across reconnections.
pub struct Memory { reception: Vec<u8>, tcp_rx: Vec<u8>, tcp_tx: Vec<u8>, emission: Vec<u8>, bus: Bus, _one: One }
impl Memory {
    /// No wait, largest first, each down to the HTTP floor. `Busy` or `NoMemory`.
    pub fn take() -> Result<Memory, Error>;
    /// For `TcpSocket::new`, and for `connection`.
    pub fn split(&mut self) -> (Tcp<'_>, Records<'_>);
}
/// The bus of the badge reader (below).
struct Bus { store_wait: Cell<Duration>, wanted: Cell<bool>, held: Cell<Option<reader_bus::Held>> }
pub struct Paced<'a, 's> { socket: &'a mut TcpSocket<'s>, bus: &'a Bus } // Read + Write

pub struct Connection<'a, 's> {
    pub tls: TlsConnection<'a, Paced<'a, 's>>, // the caller's reads and writes, after `handshake`
    bus: &'a Bus,
}
/// On a socket that the caller has resolved and connected, 10 s each.
pub fn connection<'a, 's>(socket: &'a mut TcpSocket<'s>, records: Records<'a>) -> Connection<'a, 's>;
impl Connection<'_, '_> {
    /// The boxed handshake, 15 s in all, the first wait for the reader included. The box, the
    /// verifier and the reader's bus are free after it, even when this future is dropped. A failure
    /// is logged here.
    pub async fn handshake(&mut self, host: &str, trust: Trust<'_>) -> Result<(), Error>;
}

pub enum Error { Busy, NoMemory, ClockNotSet, Timeout, Certificate(CertificateError), Handshake(TlsError) }
impl Error {
    pub fn name(self) -> &'static str;
    pub fn reason(self) -> &'static str;
}

pub const HANDSHAKE_MAX: Duration = Duration::from_secs(15);
pub const READ_MAX: Duration = Duration::from_secs(10); // set by the caller around each read
pub const WRITE_MAX: Duration = Duration::from_secs(5); // the same, around each write and each flush

/// Abort, 200 ms at most for the RST to leave, drop.
pub async fn reset(socket: TcpSocket<'_>);
```

`Memory::wipe`, for the MQTT password, comes with its first use. The number of signatures, the size of the box and the free heap during a handshake are notes of the test images. A connection is a structure and not only the library's type: the handshake needs the reader's bus, which the library hides.

- **Time limits** are Embassy timers: those of the network stack stop with the link (A33). A call that runs out of time is dropped, and its owner ends the connection.
- **Reader** (A27): the computations of a handshake follow the bytes received. The bus is held from those bytes to the next wait on the network, and **never during a wait on the network, the ACK of our own messages included**: `Paced` frees it before each read, write and flush, and takes it when a read brings bytes. `handshake` takes it before the first message. When it frees it, `Paced` lets the other tasks run **twice**: the executor starts with the task woken last, and after a single pause the handshake could take the bus back before the reader. A wait for the bus that runs out (250 ms, as elsewhere) is the last of that handshake, which goes on without it: a stalled reader would else cost 250 ms at each record. After the handshake `Paced` leaves the bus alone, or each sector written would wait for it.
- **Store of the user** (D1b): when bytes have arrived, and before it takes the bus, `Paced` waits until no change is due, no command is under way and no store runs, 2,000 ms in all for one handshake.
- **No TLS close**: neither use needs one. MQTT has sent its DISCONNECT, the update has its whole answer; the socket is then aborted.
- **Log**: the reason of a refusal is written as a fixed text, not with `{:?}`, whose names would go to the static RAM.

| `Error` | Name | When |
|---|---|---|
| `Busy` | `busy` | A connection already exists |
| `NoMemory` | `no_memory` | A buffer or the box of the handshake is refused |
| `ClockNotSet` | `clock_not_set` | Dates to check, and no clock |
| `Timeout` | `timeout` | 15 s |
| `Certificate` | `tls_certificate` | Certificate refused; a host that no certificate can name |
| `Handshake` | `tls_handshake` | Everything else before the connection is open, a cut included |

Once open, the caller gets the `TlsError` of the crate. `InsufficientSpace` is a record too large; any other one is a lost connection.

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

In this change TLS is in the test images only: nothing calls it in a release image. The limit of the release image, its static RAM and its heap change with the first use, in `m6-github-update`.

`test esp32s3` was 1,459,408 B on 2026-12-30; with TLS it would pass its limit of 1,572,864 B. The images that are never shipped get 1,769,472 B, 90 % of the slot.

### D11. Test route

`POST /debug/tls`, test images only, with an installer session on a board like the other `/debug` routes:

`{"address":"10.0.2.1","port":8443,"host":"tls.test","authority":1,"send":200,"read":4096}`

| Point | Choice |
|---|---|
| Address and name | Apart, since test names do not resolve (A34) |
| Authorities | Built into the test images and chosen by number; 0 is the four of the release. A body is too small for a certificate |
| Where it runs | In the request, in a box of its own like the upload: the nesting of the update, so the stack read is the one that counts |
| MQTT | Gives its memory and its socket up first, as for an update: a 13th socket would reset the unit (A28) |
| Limits | 10 s to connect, `tls.rs`'s for the handshake, each read, write and flush, 60 s in all. Without room for the answer, refused at once (503 `busy`) |
| Answer | Error, times, signatures, free heap before, while the box is held and after, main stack, and `second`: what a second `Memory::take` got while connected |

## Failure modes

| Step | Event | Result |
|---|---|---|
| Memory | Not enough | `no_memory`, what was taken is freed, the caller tries later |
| | Another connection exists | `busy` at once, the first one goes on |
| | An HTTP client or the access point wants memory at the same time | Whoever comes last is refused alone at the HTTP floor |
| Connection | No clock | `clock_not_set`, nothing is sent |
| | No free socket slot | Cannot happen: MQTT and the update never have one together |
| Handshake | No memory for its box | `no_memory`; an update counts it as a cut and tries again |
| | Wrong name, date, authority or signature | `tls_certificate`, closed before any application data |
| | Chain too long or split | `tls_certificate` or `tls_handshake`, closed |
| | No certificate, or no proof of its key | `tls_handshake`, closed before any application data |
| | Empty record, handshake message in an open session | The connection ends with an error, or the record is passed over (D1) |
| | More than 3 signatures to check | `tls_certificate`, closed |
| | Server silent, link down | `timeout` after 15 s |
| | Our message is not acknowledged | `timeout` after 15 s. The reader's bus is free meanwhile: the reader is polled, and flash writes do not wait |
| | Badge reader in a transfer | The computation waits for its end, 250 ms at most, once: after that the handshake goes on without the bus |
| | Off by the user | Applied and stored after the computation under way (D1b) |
| | Dropped by its caller: network lost, factory reset, update | Box, verifier and reader's bus freed at once, socket aborted, then the memory |
| Exchange | Record larger than the buffer, key update | Connection ended with an error |
| | Connection cut without a proper close | An error, never the normal end of a transfer |
| | Call dropped | Nothing is lost: the next one goes on from there. The owner of the connection still ends it when a time limit has run out |
| End | Caller's own future dropped | No RST; everything is freed, and the server times out alone |
| Any | Restart or power cut | Nothing is stored: nothing to repair |

| Always true | Checked in |
|---|---|
| Two connections never exist together | 2.1, 3.1 |
| After any end, the heap, the socket slot and the reader's bus are as before | 3.1 |
| No computation of a handshake falls in a transfer of a reader that answers | 3.2, 4.1 |
| Nothing is sent before the server has proven its key | 1.7 |

## Risks

- **Time on the processor.** Up to 1.1 s without the page, MQTT or a write of the settings, at each opening with P-384 (D1b). The emulator's speed on these computations is not known: only the board can tell.
- **The next published `embedded-tls`.** Its date is not known. Nova is published with the pinned fork if it comes later (owner, 2027-01-01); the return to crates.io is a change of two lines, if the interface is still the one of the pin.
- **Two versions of SHA-256** in the image: gone with the pin, which uses the same one as Nova.
- **Three more sources than crates.io**: the fork, `embassy-rs/embassy` and `embassy-rs/unitrait`, which the second one uses, each at a fixed commit in both lock files. They go with the return to crates.io.
