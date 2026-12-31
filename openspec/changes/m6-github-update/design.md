# Design

## Context

Decided on 2026-12-27: the browser finds the version, the charger downloads the image. Kept here. The path changes: the study went through `github.com`, then its download host.

Crates touched: `api` (admission, address, answers of the server, tested on the host), `firmware/esp32`, web UI, one workflow.

## Facts

| # | Fact | Evidence |
|---|---|---|
| B1 | `github.com` changed its certificates between 27 and 31 December 2026: Let's Encrypt with P-384, five times out of five. Its redirection has 5,753 B of headers and a signed address of 922 B | probe, host |
| B2 | A GitHub Pages site answers directly, with an RSA chain up to ISRG Root X1, and lets any page read it (`access-control-allow-origin: *`) | probe on another project's site |
| B3 | It serves ranges. 20 ranges of 4,096 B on one connection, with our client in 6,144 B: accepted, 206 each time, headers of at most 755 B | probe, host |
| B4 | Pages keeps a file for 600 s in its cache, and advises at most 100 GB a month and 1 GB of site | `cache-control` seen; limits read again in GitHub's documentation on 2026-12-31: 1 GB of site, 100 GB a month (soft, about 66,000 updates), 10 minutes per publication, and a 429 answer when a limit applies |
| B5 | The upload code runs in the request's own boxed future, takes 4,096 B sectors and already waits for the pause proof and for MQTT's memory | `firmware/esp32/src/http/upload.rs` |
| B6 | The request goes on when its client leaves: the restart follows the switch whatever the client does | `firmware-update`, "The restart follows a switch" |
| B7 | A release is a tag `vX.Y.Z` on a clean commit, and its descriptor carries it | `firmware/esp32/README.md`, "Version of a release" |
| B8 | The UI is 131,057 B of 131,072 B | build of `9046623d` |
| B9 | Pages is enabled on the repository, source GitHub Actions, HTTPS enforced; nothing is published yet | GitHub API, 2026-12-31 |
| B10 | A file of a release page starts at `github.com` (B1), which redirects to `release-assets.githubusercontent.com`. That second host has the RSA chain of B2 and serves ranges. Neither answer has an `access-control-allow-origin`, so the charger's page cannot read the file or its address either. `api.github.com` has the P-384 chain too | `openssl`, `curl` on another project's release, 2026-12-31 |
| B11 | With 2,048 B of TCP reception, an answer of 4,873 B takes about 3 round trips. A file of 1,500,000 B, 367 ranges, then stays within 300 s, flash included, up to a round trip of about 200 ms | calculated; 31 ms from the board to GitHub, `m6-tls-client` A23. The site takes 367 ranges in a row on one connection: 1,503,232 B of a file of another project in 3.2 s from a PC, headers of at most 677 B, 2026-12-31 |

## Decisions

### D1. GitHub Pages, one host

| Address below `https://kipk.github.io/openevse-nova/` | Content |
|---|---|
| `latest.json` | `{"version":"v1.2.0"}` |
| `firmware/v1.2.0/nova-esp32.bin` | The update image |

One host, one certificate profile, no redirection, no address to keep. A published file never changes: a new version is a new address, so the cache cannot mix two images.

On a tag `vX.Y.Z`, a workflow builds the release, checks that the build printed `help: vX.Y.Z`, creates the GitHub release with the update and USB files, then publishes the site with the last three versions, taken from the GitHub releases. No image enters the history of the repository.

The release page stays the public place, for people and for the update by file. The site holds a copy of the same file, made by the same workflow run.

*Rejected*: the charger reading the release page itself (B1, B10: possible since P-384 is accepted, `m6-tls-client` D2. But it takes two connections, a redirection with a signed address of 950 B and 5.8 KB of headers, for the same result; it is the way out if Pages stops being usable); `raw.githubusercontent.com` (images in the git history); a server of our own.

### D2. The page asks, the charger fetches

The page reads `latest.json` on a press, compares it with the version shown, and posts only `{"version":"v1.2.0"}`. The charger builds the address from fixed text, the version and its own chip. No address ever comes from a request, so the route cannot be used to reach another host.

### D3. Same path as the upload

`POST /api/v1/installer/firmware/download`. `upload.rs` is split: admission, PIN, hold, pause proof, MQTT's memory, sectors and switch are shared; only the source of the bytes differs (request body, or ranges). The request stays open until the end and answers what the upload answers. So: no new task, no job to follow, no new state, and `firmware_update` already shows the progress.

Order, once MQTT holds nothing, in one step without a wait: `tls::Memory`, then the work block with its reserve (`m6-tls-client` D4). The admission adds `Memory::BYTES` to what an update needs. The memory is kept to the last range, then freed before the switch.

The size is known only after the first range. The checks that need it (slot, end of image) come then, before the first erase.

A phone may give up on a request without an answer for a minute. The page therefore follows `firmware_update` in the state, as it does today, and concludes from it if the request is lost.

### D4. Ranges of one sector

`Range: bytes=n-n+4095` on one connection kept open. One range is one flash sector. Accepted: status 206, `Content-Range` with the expected start and an unchanged total, `Content-Length` equal to the range, no `Transfer-Encoding` nor `Content-Encoding`. Anything else ends the update. Header lines are read one at a time in 256 B, 4,096 B in all; other lines are skipped.

A cut resumes at the next sector over a new connection. Nova waits 2 s before it connects again. Three cuts in a row without a new sector end the update, and so does a cut on the tenth connection: a site that closes after each range would otherwise cause hundreds of openings, each one delaying an Off (`m6-tls-client` D1b). Bounds: 10 s for a read, which returns once a whole record is there, 5 s for a request to leave, 300 s in all. Each cut, a refused box of the handshake included, ends the connection and aborts the socket; the next one uses the same memory. The connection is not closed at the end, only aborted: the whole answer is there.

### D5. Memory

Figures of `m3-vehicle-data` on the classic board, MQTT given up, reserve of today:

| Event streams open | Free | Reserve and work block | Left | TLS connection | Rest |
|---|---:|---:|---:|---:|---:|
| 1, pause proven | 82,136 | 50,784 | 31,352 | 13,312 | 18,040 |
| 2, pause proven | 75,384 | 50,784 | 24,600 | 13,312 | 11,288 |
| 1, not proven | 82,136 | 63,072 | 19,064 | 13,312 | 5,752 |
| 2, not proven | 75,384 | 63,072 | 12,312 | 13,312 | refused, `busy` |

`m6-ap-memory` adds about 15,000 B of free heap while the access point is off, so the last line should pass too. The study could not promise two streams. Ranges make it possible while the pause is proven. To be confirmed in 4.2.

The box of the handshake, 1,776 B of the 13,312, is freed before the next sector. The admission counts it too, so that a reconnection does not take it from the reserve that stores an Off quickly.

### D6. What makes an image trusted

The server is verified by TLS. The image must then be whole (SHA-256 of the format), made for this chip, be Nova, and carry exactly the version asked for. This is the trust of the update by file, plus the origin.

**No signature of our own** (owner). It would protect against someone who takes over the GitHub account. The signing key would have to live outside GitHub, and be used by hand at each version: kept in the workflow, it falls with the account. It could be added later without a change of the addresses.

### D7. Without the charger's own download

The page could read the image from the same site (B2) and send it as a file: no TLS, no memory, about 200 B of page. The difference: the page must stay open and the phone needs Internet and the charger at once, and Home Assistant could not start an update later. Not chosen, since the request is a download by the charger. It is the way out if the download does not fit in memory or stack.

### D8. The release image gets TLS

`tls.rs` leaves `test-hooks`. The release limit becomes 1,572,864 B, the one already set for an image with TLS, and the limit without TLS goes away. The client takes static RAM (912 B in the test image, `m6-tls-client` A2, part of it for the test route), which the heap gives. About 36,000 B of flash are left for this change and `m6-mqtt-tls`.

### D9. Another site for the tests

Test images only: `POST /debug/update-site {"address","port","authority"}` sends the next downloads to a local server, with a test authority. The name checked and the path stay those of the release. A release image has neither the route nor the authority.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Press | No Internet for the phone, or bad `latest.json` | The page says that it cannot check; sending a file stays |
| Admission | Charge, PIN, unconfirmed image, other update | Same refusals as the upload; nothing fetched |
| | No clock | 409 `clock_not_set` |
| Hold taken | Pause not proven and heap too low | 503 `busy`, hold released, MQTT back |
| Memory | TLS memory or work block refused | 503 `busy`, hold released, MQTT back; nothing erased |
| Connection | Name, certificate, network | 502 `download_failed` with its reason; nothing erased |
| First range | Version not published (404) | 502, reason `not_published`; nothing erased |
| | Larger than the slot | 413, nothing erased |
| | Not Nova, other chip, other version | 422 `invalid_image`; nothing erased, the descriptor is in the first 4,096 B |
| Next ranges | Cut, silence, no memory for the handshake | Resumed at the next sector with the same memory; after three in a row without a sector, 502 with the reason of the last one |
| | Empty record from the server or from someone on the path | Restart of the Wi-Fi board with `embedded-tls` 0.19.0; the previous image starts |
| | Connection closed by the site again and again | At most 10 connections, 2 s apart, then 502 with the reason `tcp` |
| | Network lost for more than 60 s | The access point starts. Its addresses fit in the memory left, its page may not until the update ends, 300 s at most |
| | Total changed, wrong range | 502; the slot is partly written, the running image is not touched |
| | Vehicle plugged in | Stays paused, the update goes on |
| | Off by the user | Stored between two sectors, as today |
| | Client gone | The update goes on |
| | Factory reset asked | Refused `busy`, as today |
| | Power cut | The previous image starts |
| End | Checksum wrong | 422, no switch |
| After the switch | New image does not start | Returns to the previous one by itself |
