# Design

## Context

The connection itself is `m6-tls-client`; its facts A1 to A34 and D1b, D5 and D7 apply. Reviewed on 2027-01-01 by `architect` and `safety-reviewer`; both reviews are folded in here.

## Facts

| # | Fact | Evidence |
|---|---|---|
| C1 | A record holds at most 560 B, and the MQTT record can be near it. A certificate does not fit | `config/src/codec.rs`, `MAX_RECORD_LEN` |
| C2 | The data partition has 32 sectors on the 4 MB table, 864 on the 16 MB one. Used: 0 and 1 by the history, 2 to 29 by the language packs, and 32 to 87 on the 16 MB table (`m6-language-packs` D2), the last one by the flash test of the test images. Sector 30 is free on both | `partitions/*.csv`; `nvs-map/src/partition.rs` |
| C3 | The session runs `poll()` in a `select` and drops it when a publish is due | `firmware/esp32/src/mqtt.rs`, `session` |
| C4 | `poll()` also writes and flushes: the PINGREQ and what is left to send. It can be dropped only if the read, the write and the flush under it can. Since `m6-tls-client` 1.8 they can. Tried with both versions of MQTT, one byte at a time, each wait dropped: no message lost or repeated (0.1) | `minimq` 0.13.6, `session/drive.rs`; `tls-client/tests/mqtt.rs`, `dropped_calls.rs` |
| C5 | `minimq` costs 28,896 B; built twice, for a clear and an encrypted connection, it could cost that twice | `firmware/esp32/Cargo.toml` |
| C6 | `rustls-webpki` refuses a self-signed certificate used by the broker itself. This is what one `openssl req -x509` command makes | host probe |
| C7 | Private authorities with P-256, RSA 2048 and RSA 4096 keys are accepted, by name or by address | host probe, `m6-tls-client` A10 |
| C8 | 4 MB board, two event streams, no MQTT session: 93,180 B free. A clear session holds 6,456 B | `m6-tls-client` 4.1, 2026-12-31; `m3-mqtt-discovery` A4 |
| C9 | A broker may put several packets in one record, up to 16,401 B, in MQTT 5 and 3.1.1 alike: table below. With the TLS option that asks for records of 4,096 B, the three brokers obey, 4,113 B at most | probe 0.2, 2027-01-01, brokers on the PC |
| C10 | `release esp32` is 1,548,864 B of 1,572,864 B: 24,000 B left. The page has 1,577 B left and its prototype needs about 1,600 | builds of 2027-01-01 |
| C11 | `main` of `embedded-tls` made the test image larger by about 206,000 B, bench included, against 120,928 B for 0.19.0 | `m6-tls-client` A26 |
| C12 | MQTT settings are refused (409) until the running image is confirmed. An image that goes back by itself does it before that | `config/src/manager.rs`, `mqtt_stage_allowed`; `firmware/esp32/src/validity.rs` |
| C13 | A request buffer holds 2,048 B with the headers, a body 1,024 B. The `config` task alone writes the flash | `firmware/esp32/src/http.rs`; `api/src/guard.rs`; `config_task.rs` |
| C14 | The stored settings have a revision. When it changes, every reading is cleared, a connected session closes in order within 1 s, another attempt is cut at once | `mqtt.rs`, `completed`, `watch`; `api/src/mqtt/dispatch.rs` |

Largest record (C9), with the option that asks for 4,096 B and without it:

| Received | Mosquitto 2.1.4 | EMQX 5.8.6 | HiveMQ CE | With the option |
|---|---:|---:|---:|---:|
| 200 messages per second, 60 and 400 B | 430 | 430 | 1,685 | not read |
| 300 retained messages of 200 B, one subscription | 229 | **16,401** | 245 | 4,113 |
| 50 messages of 60 B sent at once, 40 times per second | 89 | 3,567 | 3,633 | not read |
| 50 messages of 400 B sent at once, 20 times per second | 430 | **16,401** | **16,400** | 4,113 |

Nova is far from the bold cases: one subscription at a time, each waited for, to topics without wildcard except the commands. Only live messages can then share a record, and it takes 6,100 B of them at the same moment. Session tickets, sent after each opening: 1,286 B at most.

## Decisions

### D1. Which certificate is trusted

| Stored | Trusted |
|---|---|
| Nothing | The authorities in the image (`m6-tls-client` D6) |
| A certificate | That one alone: as an authority, or as the exact certificate of the broker |
| A damaged one | Nobody: no connection is opened, the error is `tls_certificate` |

The exact match answers C6: the broker presents the very certificate that the user gave and proves that it holds the key. Its name and dates are not checked then, and no clock is needed, which also serves a house without Internet. Any other certificate goes through the full check. `tls_client::Trust` already does all this.

*Rejected*: "accept any certificate", which protects a password from nobody who can answer in place of the broker; trusting the first certificate seen, which breaks at each renewal.

### D2. One sector for the certificate

Sector 30 of the data partition: a mark of Nova with a format number, then the length, a CRC and at most 2,048 B of DER. To store: erase, write all but the mark, read it back, write the mark. To remove: erase. One flash call per step, in the `config` task after the settings, the range checked before each call, as for the history.

| Found | Meaning |
|---|---|
| No mark: blank, another firmware's data, a store that was cut | None stored |
| Mark, right CRC | Stored |
| Mark and wrong CRC, or a read error | Damaged (D1) |

So a power cut or a write error during a replacement may lose the former certificate. The user has the file and sends it again. Until then the known authorities apply, which opens nothing to a private broker. At the start only the mark is read.

*Rejected*: two sectors and a sequence number, to keep the former one: more code for a rare cut with the user present; the settings partition (C1); a file system.

### D3. From the page to the flash, and to the session

- `tls` is one optional entry of the MQTT record, 4 B, written only when on. A full record refuses it like any text too long.
- The page sends the certificate as DER on a route of its own. The body, 2,048 B at most, goes to the front of the request's reply buffer, so it takes no heap of its own. It is checked there: one certificate, a key that Nova can use. `config` then takes two copies, 4,120 B, above the reserve of an update or 503 `busy`, as a job in the slot of the MQTT settings: a second change gets 503 `busy`, an image not confirmed 409.
- **A store or a removal acts as a change of the settings** (C14), also when it fails after the erase: new revision, readings cleared, session or opening ended. No reading or command of the former session counts afterwards. The readings received over HTTP are cleared too, as after any change of the MQTT settings today: the next message brings them back, and an overrun signal is given again by its sender.
- An attempt notes the revision first, then asks `config` for the certificate. A change in between moves the revision and cuts the attempt. The copy is freed with the handshake. **Corrected in 3.2** (2027-01-02): it asks before the TCP connection and not after, since a damaged certificate must open none (spec `config`); the copy is held up to 10 s longer, and counted. `config` gives no answer while a certificate is being stored or removed. MQTT looks at this again after the handshake, before the CONNECT: the revision only moves at the end of the store.

The entry needs its line among the exceptions of `schema.rs`: an older image ignores it and would connect in clear. *Not taken*: a new version of the record, which that image could not read. Going back by hand is not supported before publication (owner), and the automatic return comes before the option can be changed (C12). Left: a confirmed image damaged in the flash, if the other slot holds a version without TLS.

### D4. The password is never sent in clear by surprise

- No fallback to a clear connection.
- Turning `tls` off with a password stored asks for the password, like a change of host.
- The certificate route always asks for a session, even while the MQTT page is open: with a certificate of their own, someone on the network could take the place of the broker and receive the password.

*Not taken*: a session for the other MQTT settings too. The user chooses which pages ask for the password, and MQTT does by default (owner). The guide says that an open MQTT page lets anyone on the network change the broker.

### D5. The session

One type of connection with two cases, clear and encrypted, so `minimq` is built once (C5). The session goes on owning its socket: `tls::Memory` replaces its two TCP buffers, and `tls::handshake` runs between the TCP connection and the CONNECT. `held_bytes()` reads 0 only once that memory is freed. The end keeps its order, `offline`, DISCONNECT, abort, without a TLS close.

**As written in 3.2** (2027-01-02): each attempt has its own box, clear or encrypted, and both run the same `session`, on `Link`, an `enum` of two cases. `minimq` is in the release image once. Everything taken is counted by a guard, in the step that takes it, and dropped after it. In the emulator, what `held_bytes()` loses from an encrypted session to a clear one is what the heap gives back, to the byte (8,728 B).

The loop stays as it is: `poll()` in a `select`, dropped when a publish is due. This needs the `embedded-tls` of `m6-tls-client` 1.8 (C4), the owner's fork pinned until the next published version. It had to fit: `release esp32` at most **1,560,864 B** with it, which left the 12,000 B of this change (C10, C11). That stop no longer applies: the owner raised the limit to 1,671,168 B on 2027-01-01 (`m6-language-packs` D12).

**It fits, with a stub** (probe 0.3, 2027-01-01, `main` `b976b3c` with PR #245; the published version may differ):

| `release esp32` | Bytes |
|---|---:|
| 0.19.0, today | 1,548,864 |
| The next version as documented | 1,628,064 |
| With our own drivers that cannot sign, and a stub in the place of the `rsa` crate | **1,551,280** |

What makes it larger is the signature of client certificates, which Nova never makes. The library links the `rsa` crate as soon as RSA is offered, and RSA must be offered: without it `kipk.github.io` sends no certificate. The stub, 60 lines through `[patch.crates-io]`, has a key that cannot exist. The same schemes are offered and no server is lost. A setter for the offered schemes in the library would remove it (4 lines; for the owner to propose, if they want). Dropped reads, writes and flushes were resumed without a loss, one byte at a time. **In the tree of 1.8**: 1,563,360 B (2027-01-01), with the rest of this branch in it; 0.19.0 was not built on the same tree. The stack is in D7.

**If it does not fit, or comes too late**: 0.19.0, with reads dropped only before the first byte of a record. Nothing is lost then: the header is the first thing read, and nothing is kept before it (`record_reader.rs`, `next_record_header`). `TlsConnection` would count the bytes of the record, and the loop would let one that has begun end before it publishes; keepalives would need the same care. **Unverified**, and the two panics would stay: publishing is then a question for the owner.

*Rejected*: to wait for data on the socket, then run `poll()` to its end. Two messages in one record leave the second one in TLS while the socket is empty.

### D6. When a connection is opened

| | |
|---|---|
| Image not confirmed yet, about 30 s after an update | No encrypted one: a broker that makes Nova reset must not cause the return to the former version |
| Restart requested | None, clear or encrypted |
| `tls_certificate` | 60 s later: these attempts compute signatures |
| `clock_not_set` | 60 s later, or within 5 s of the clock being set |
| Any other end, a cut during the handshake included | The usual delay: 2 s doubling to 60 s, back to 2 s after a session of 60 s |
| Nova reset during an encrypted attempt, or in the first 60 s of its session | 5 minutes after the start, or at once with new settings |

A broker that refuses for days costs at most 932 ms of core 0 in one go, about once a minute. One whose proof of the key is wrong (`tls_handshake`) makes Nova compute the signatures too, at the usual delays: a few times in the first minute, then once a minute.

**A broker that makes Nova reset** (safety review of 3.2, 2027-01-02). On a confirmed image the attempts would follow one another at each start, with no time to log in and update. A word in the RTC memory that a reset keeps, beside the hand-over note, says that an encrypted attempt is under way. It is written just before the first wait of the attempt, and cleared when the attempt ends, after 60 s of session, and when a restart is requested, an update's included. A start that finds it waits 5 minutes (`api::mqtt::reconnect::Reconnect::at_start`, host tests). An update or a language that is given up does not shorten that wait; new settings or a new certificate do. Any other reset in that time makes Nova wait as well, without the readings of MQTT: load shedding then uses its fallback. A loss of power clears the word, but a short dip of the supply may not: then Nova waits too, rightly should the handshake itself cause the dip.

An update waits **2,000 ms** instead of 500 for MQTT's memory: a computation keeps core 0 up to 932 ms (bound 1,200), then the socket has 200 ms to leave. The hold of an update (`m6-github-update` D4b) becomes 6.5 + 300 + 10 + 63 = 379.5 s at worst, with the 1.5 s for the heap that a store borrows, below its 400 s.

### D7. Memory

| | Bytes |
|---|---:|
| Calculated before 3.2; as written, below | |
| Free, two event streams, no MQTT (C8) | 93,180 |
| Clear session | 6,456 |
| More when encrypted: TLS buffers 7,168, state 1,296, TCP reception 1,024 | 9,488 |
| **Free, encrypted session** | **77,236** |
| More during the handshake: its box 1,712, the certificate 2,048 | 3,760 |
| **Free, during the handshake** | **73,476** |

Calculated, to be read in 4.2 and 6.1. Limit: 73,728 B once connected.

**As written** (3.2, 2027-01-02, sizes read from `release esp32`): both sessions are smaller, their future no longer holds its arguments twice.

| | Bytes |
|---|---:|
| Clear session: TCP 2,048, `minimq` 1,536, future 2,816 (3,384 before 3.2) | 6,400 |
| Encrypted session: `tls::Memory` 10,240, `minimq` 1,536, future 3,360 | 15,136 |
| **Free, encrypted session** (93,180 less it) | **78,044** |
| **Free, during the handshake**, with the longest certificate | **74,284** |

In the emulator (ESP32-S3, one page, whose heap is not that of the classic ESP32): 84,572 B free once connected, 93,300 B with a clear session.

MQTT holds this memory as long as it is connected, so it takes it only if `CACHE_HOT_RESERVE` and the table of the fast cache (`CACHE_SLOT_TABLE_BYTES`) stay free beside it, the handshake included: a page can then be opened to give an Off. That is 45,208 B (`HEAP_RESERVE_HELD_BYTES`), against 73,476 B calculated. **Decided on 2027-01-02** (coordinator, after both reviews of 3.2): without the entries of the fast cache, 12,288 B more, since MQTT brings the readings of load shedding and open pages must not keep it out. So the store of that Off is not promised to be fast: it may take the 5,000 ms allowed when the heap is low. The charger gets the Off before its store. Nothing is kept for the access point (`m6-ap-memory` D3).

**With four event streams open**, all there can be (4.2, emulator, 2027-01-02): an encrypted session opens beside them, 51,392 B free once connected, about 5,500 B more without the request that reads it. A stream takes 6,924 B there. By calculation the classic ESP32 has 64,196 B free in that state, 60,436 B in the handshake, 15,228 B above the reserve. 51 refused brokers, one after the other, give everything back.

Stack, with today's frames of the MQTT task (144 + 240 + 3,344) and those of `m6-tls-client` D5, two intermediates: 20,736 B with P-384, **22,480 B with a P-256 authority**, against 24,576 B. Added up again in 3.2, which changes the task's own frame:

| Frames, `release esp32`, 2027-01-02 | P-384 | P-256 authority |
|---|---:|---:|
| Start of the chip, MQTT task, attempt: 144 + 2,544 + 288 | 2,976 | 2,976 |
| `Connection::handshake`, now a frame of its own | 112 | 112 |
| Boxed handshake, `embedded-tls`, certificate, chain | 6,224 | 6,224 |
| `rustls-webpki`, 3 levels | 4,464 | 4,464 |
| Signature | 6,320 | 8,064 |
| **Total**, 24,576 at most | **20,096** | **21,840** |

`test esp32`: 19,920 and 21,664 B. The deepest path of an open session is about 12,800 B. Interrupt frames are not counted.

**On the 4 MB dev board, by an agent** (2027-01-02, `test esp32` of `06b4d1b4`, one core, Mosquitto on the local network, chains of three signatures, simulated controller):

| | P-256 | P-384 | Bound |
|---|---:|---:|---:|
| `connecting` to `connected`, 12 and 5 times | 774 to 821 ms | 1,512 to 1,560 ms | |
| Core 0 in one go, at worst | 314 ms | 887 ms, 908 with the Offs | 1,200 |
| RAPI gap, at worst | 1,059 ms | 1,057 ms | 2,000 |
| Main stack used | 20,496 B | 20,616 B with the Offs | 24,576 |

- Free heap: 107,952 B with MQTT off. Encrypted session connected: 91,376 B with one event stream, **84,452 B with two** (73,728 at least), 77,528 B with three, 6,924 B each. While the unit waits for the broker's answer in the handshake, 2,100 B less. More than calculated above (78,044 B with two).
- Ten minutes with a reading a second: 600 sent, none missing in the 60 looks, no session lost, RAPI gap 1,062 ms.
- A language (French, 19,785 B) in 2.2 s: session ended at once, pack kept, session back 1.7 s after the download. RAPI gap 1,056 ms, stack unchanged. From a fresh start the lowest heap noted, 82,964 B, did not move; it is only noted at some points, so this is no proof of the lowest.
- The Offs are in `m6-tls-client` 4.1.

**Small records are asked for** (C9; coordinator, 2027-01-01): in 3.2, the MQTT connection asks the broker for records of 4,096 B at most, through the library's setting. No burst can then pass the 6,144 B buffer. The price: a broker that obeys splits a certificate message above about 4,080 B, which is refused, instead of 6,100 B. Two certificates with RSA keys take about 3,000 B, and the guide says to keep the chain short (5.2).

## Failure modes

| Step | Event | Result |
|---|---|---|
| Sending | Client gone before the end, body too long, not a certificate | Nothing stored, the former one stays |
| | Client gone after it | The store goes on |
| | A store and a removal at once, or with another MQTT change | The second one gets 503 `busy` |
| | Less heap than `HEAP_RESERVE_BYTES` left beside the copies, during an update for example | 503 `busy` to a store: an Off stored meanwhile must keep its read cache. A removal takes no copy and is not refused |
| | Restart already asked | 503 `busy`: the erase could be cut by the end of the wait, and the former certificate lost for nothing |
| | Storage that is read only | 503 `storage_error`, as every setting |
| Store | Power cut or restart, at any step | The former one before the erase, the new one after the mark, none between. Cut during the erase itself: possibly a damaged one (D1) |
| | Write error | 503, none stored, the session ends |
| | Factory reset | The step under way ends, the job is dropped, sector 30 is erased in its turn |
| | Off by the user | Stored before the next step |
| | Update under way | One step between two flash calls of the update, never at the same time |
| Start | Another firmware's data in the sector | None stored |
| | Damaged certificate | No encrypted connection, `tls_certificate`, charging not affected |
| | No usable data partition | 503 to a store; the known authorities apply |
| Connection | Certificate refused | `tls_certificate`, 60 s |
| | TLS 1.2, clear port, client certificate asked for, certificate message over about 4,080 B (D7) | `tls_handshake`, or `timeout` if the broker stays silent; usual delay |
| | Cut, broker that starts again | The same errors, usual delay |
| | Accepted, then closed by the broker | Usual delay |
| | No clock, dates to check | `clock_not_set` (D6) |
| | Not enough memory, or `busy` | `no_memory`, usual delay |
| | Certificate or settings changed meanwhile | Cut at once, new attempt with the new ones |
| | Restart or update asked meanwhile, at any point before the session is open | The computation under way ends, 1,200 ms at most, then all is freed. A session already open goes on until the reset |
| | Off, overrun signal or badge meanwhile | As in `m6-tls-client` D1b and D7 |
| | Record that made `embedded-tls` 0.19.0 panic | An error since 1.8, usual delay. Should another defect reset the board: the controller goes on, a new image on trial is kept, and the next attempt is 5 minutes after the start (D6) |
| Session | Record above 6,144 B, from a broker that ignores the size asked for (D7) | Session ended, counted as oversized, usual delay |
| | Certificate replaced or removed | Session ended, readings cleared (D3) |
| | Broker certificate renewed, exact match stored | `tls_certificate` until the new one is given. The guide advises to give the authority |
| | Update, factory reset, network lost | As today: dropped and freed |
| Readings | Any end of session | Load shedding uses its fallback once they expire or are cleared |
| | The 5 minutes after a reset during an encrypted attempt (D6), with the grid power by HTTP and the power limit by MQTT | As with a broker that is down when Nova starts: the received limit is absent, the configured one applies, which is the higher of the two. Accepted: it is the limit of the subscription, and it holds |
| | The same 5 minutes, overrun signal by MQTT | Off until its next live message, as after any restart (`grid-measurement`). With the fallback `min`, a charge that it had paused may go on at 6 A |
| Commands | The same 5 minutes | None by MQTT, an Off of Home Assistant included. The page, the button and the badge act as usual |
| Update | Image never confirmed | No encrypted session until it is replaced at the next restart |
| | Automatic return to the former version | The option is as that version left it (C12) |

| Always true | Checked in |
|---|---|
| Nothing is sent to a broker accepted with a certificate that was replaced or removed | 4.1 |
| A reading or a command from before a change of certificate never counts after it | 2.3, 4.1 |
| No flash call for the certificate leaves sector 30 | 1.2 |
| With the option on, nothing is sent in clear to the broker | 4.1 |

## Safety self-check of 3.2 and of the changes after its reviews (2027-01-02)

| | |
|---|---|
| 1. Check, then use | `admit` and the allocations are one step without a wait: stop, restart and yield flags, upload memory, revision, then the memory. The reserve, 45,208 B, is checked last, on what is really left. The word of an attempt under way is written in the step that admits it, before its first wait. The certificate is read after the revision, and "being changed" is looked at again after the handshake, with no wait before the session starts. Each reading and command still checks the revision when it counts |
| 2. Waits between steps that go together | Certificate, TCP, handshake, CONNECT. In between another task can store or remove the certificate, change the settings, ask for a restart, an update or a reset: `watch` runs beside all of them and drops the attempt. A computation of the handshake ends first, 1,200 ms at most |
| 3. Dropped future | At the question to `config`: the guard takes the question and an answer already given back. In the TCP connection or the handshake: the future, the socket (reset sent), then the memory, wiped. In the session: as before, `tls_client` and `minimq` lose nothing when a call is dropped. `held_bytes()` is 0 only after the last block. The word in RTC memory is cleared at the end of `attempt`, which the task awaits and nothing drops |
| 4. Partial failure | 3.2 writes nothing to the flash, it reads one sector. A sector that reads as damaged is read once more, in the same step; damaged twice: no connection, `tls_certificate`. A reset in the middle of an attempt leaves the word: 5 minutes without one at the next start, the charger being controlled all along. An unknown word, from an older image, counts as none; a loss of power clears it, a short dip may not. A refused allocation gives back what was taken, `no_memory`. A power cut leaves nothing |
| 5. Time and order | Waits in milliseconds of the monotonic clock; only the dates of a certificate use the wall clock, and without it `clock_not_set`. The clock is looked at once a second at least during a wait. An answer of `config` that comes after its question was withdrawn is taken out, and never reaches the next attempt: both run on one core, and the answer is given in one step. The 5 minutes count from the start, and neither the clock nor an update given up shortens them |
| 6. What must always be true | Never in clear with the option on: the records exist, or the attempt ends (`attempt`); L2 `test_mqtt_tls.py`, `test_mqtt_certificate.py`, all bytes sent looked at. The password only after the proof: `tls_client` carries nothing before (L1). Nothing before the image is confirmed: `held_for_image_mark` (L1), and its place in the loop by reading. MQTT never acts on the charge: `mqtt_never_acts.rs`, 11 tests. Exact match, replacement with a session open and during a handshake, update, language, restart, Off and overrun signal during one, reset during one: L2 `test_mqtt_tls.py` (group 4). No attempt in a loop after a reset: `scenario_broker_that_resets_nova` (L1), and L2 |
