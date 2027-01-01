# Design

## Context

Decided on 2026-12-27: the browser finds the version, the charger downloads the image. Kept here. The path changes: the study went through `github.com`, then its download host.

Crates touched: `api` (admission, address, answers of the server, tested on the host), `config` (Nova's own restart), `firmware/esp32`, web UI, two workflows.

## Facts

| # | Fact | Evidence |
|---|---|---|
| B1 | `github.com` changed its certificates between 27 and 31 December 2026: Let's Encrypt with P-384, five times out of five. Its redirection has 5,753 B of headers and a signed address of 922 B | probe, host |
| B2 | A GitHub Pages site answers directly, with an RSA chain up to ISRG Root X1, and lets any page read it (`access-control-allow-origin: *`). The charger's own page sets no `connect-src` nor `default-src`, so its browser may read the site | probe on another project's site; `crates/api/src/ui.rs:11` |
| B3 | It serves ranges. 20 ranges of 4,096 B on one connection, with our client in 6,144 B: accepted, 206 each time, headers of at most 755 B | probe, host |
| B4 | Pages keeps a file for 600 s in its cache, and advises at most 100 GB a month and 1 GB of site | `cache-control` seen; GitHub's documentation, 2026-12-31: 1 GB of site, 100 GB a month (soft, about 66,000 updates), 10 minutes per publication, and a 429 answer when a limit applies |
| B5 | The upload code runs in the request's own boxed future (2,384 B), takes 4,096 B sectors and already waits for the pause proof and for MQTT's memory | `firmware/esp32/src/http/upload.rs`; `m2-load-shedding` design |
| B6 | A request goes on when its client leaves: the handler does not look at the client's socket. No station task drops it | `picoserve` 0.21.0, `lib.rs:425–455`; `src/http.rs`, `serve` |
| B7 | A release is a tag `vX.Y.Z` on a clean commit. The version in the image is `0.0.0+v1.2.0`: the crate's, `+`, the tag. `info.build` is the second half. A test image has a commit hash there, never a tag | `build.rs`, `export_version`; `Cargo.toml`; `src/http.rs`, `split_version` |
| B8 | The UI is 131,057 B of 131,072 B | build of `9046623d` |
| B9 | Pages is enabled on the repository, source GitHub Actions, HTTPS enforced; the repository is public, without any release. Its `github-pages` environment accepts the branch `main` only: a workflow started by a tag cannot deploy | GitHub API, 2026-12-31 |
| B10 | A file of a release page starts at `github.com` (B1), which redirects to `release-assets.githubusercontent.com`. That second host has the RSA chain of B2 and serves ranges. Neither answer has an `access-control-allow-origin`, so the charger's page cannot read the file or its address either. `api.github.com` has the P-384 chain too | `openssl`, `curl` on another project's release, 2026-12-31 |
| B11 | With 2,048 B of TCP reception, headers and a range (about 4,900 B) take about 3 round trips. The 367 ranges of a 1,500,000 B file take 165 s of the 300 s at a round trip of 150 ms; the rest is for the flash. Not measured on a board | calculated; 31 ms from the board to GitHub, `m6-tls-client` A23. The site takes 367 ranges in a row on one connection: 1,503,232 B in 3.2 s from a PC, headers of at most 677 B, 2026-12-31 |
| B12 | Records seen from Pages. 206: the headers alone (about 790 B), then 4,113 B, or 3 records of about 1,395 B. 404: the headers alone (646 B), then 9,115 B of page. 200: the headers alone, then records of 16,401 B. 416: headers only | `openssl s_client -msg`, 60 ranges on one connection, PC, 2026-12-31 |
| B13 | During an upload the page closes its event stream and reads `/state` once a second. Nothing else in the page reads `firmware_update`: a page opened again shows nothing | `connection.svelte.ts`, `beginUpload`; `api.ts`, `watchUpload` |
| B14 | `firmware_update` is null until the size is known. The gate `firmware_update` is in `closed_gates` as soon as the PIN is accepted, for 400 s at most | `src/ota.rs`, `ProgressShown`; `HOLD_MAX_MS`, `evse-core/src/charger/types.rs` |
| B15 | A factory reset and a restart asked over the API are accepted while an image is being received. The switch is then refused `busy` while the reset holds its latch | `crates/api/src/reset.rs`, `begin`; `queue/installer.rs`, `accept_restart`; test `the_switch_is_refused_while_a_factory_reset_holds_its_latch` |
| B16 | A workflow started by `workflow_run` runs on the default branch, whatever started the first one | GitHub's documentation, 2026-12-31; with a tag first: to be seen in 1.1 |
| B17 | A proven hold keeps the reserve without the 24 hot cache lines, where an Off is stored within 5000 ms, not 1000 ms | `src/ota.rs`, `HEAP_RESERVE_HELD_BYTES`; `firmware-update`, "Off during a held update with a starved cache" |
| B18 | Nova's own restart, 300 s after a first setup, does not look at the update: it would cut one. The other one, when the store gives no verdict on new Wi-Fi settings, still does: the update is lost, nothing else | `src/wifi.rs`, `take_restart_due`, called before `set_held` |

## Decisions

### D1. GitHub Pages, one host

| Address below `https://kipk.github.io/openevse-nova/` | Content |
|---|---|
| `latest.json` | `{"version":"v1.2.0"}` |
| `firmware/v1.2.0/nova-esp32.bin` | The update image |

One host, one certificate profile, no redirection, no address to keep. A published file never changes: a new version is a new address, so the cache cannot mix two images.

*Rejected*: the charger reading the release page itself (B1, B10: possible since P-384 is accepted, `m6-tls-client` D2. But it takes two connections, a redirection with a signed address of 950 B and 5.8 KB of headers, for the same result; it is the way out if Pages stops being usable); `raw.githubusercontent.com` (images in the git history); a server of our own.

### D1b. Two workflows: the release, then the site

**Release**, on a tag `vX.Y.Z`. One job builds, with read access only, in a clean directory without a cached build. It refuses a tag that is not on `main`, a version that the charger would refuse to ask for (D2) and a build that did not print `help: vX.Y.Z`. A second job, alone allowed to write, creates the release page with the update and USB files. A release that exists already is refused.

**Site**, after a successful release, or by hand. It builds nothing. It takes the published releases, drafts and prereleases left out, downloads the update file of the three highest numbers, and writes `latest.json` with the highest. So the site and the release page hold the same bytes, a failed run is simply run again, and **a bad version is withdrawn** by marking its release as a prerelease and starting this workflow by hand. That works with immutable releases too, which can also be deleted, but whose number is then lost (GitHub's documentation, 2026-12-31). No image enters the history of the repository. If the only release is withdrawn, the site's run fails and the site keeps it: a higher version, or the site taken down by hand, is then the way out.

The refusals of a tag are those of the workflow in the tagged commit: they stop a mistake, not someone who may push. "Never replaced" holds fully with immutable releases only (1.3): without them a deleted release leaves its number free.

| To deploy in spite of B9 | |
|---|---|
| The site is a workflow of its own, started by `workflow_run` on `main` (B16) | **Recommended**: no setting, and code from a tag never gets the right to deploy |
| The site is a job of the tag's run | Needs a tag rule `v*` on the environment. The way out if 1.1 shows that the first one does not start |

The repository never gets a custom domain, nor does a user site `kipk.github.io`: the redirection it brings would stop every charger. A fork that runs these workflows fills its own site, which no charger reads.

### D2. The page asks, the charger fetches

The page reads `latest.json` on a press, compares the numbers with those of `info.build`, and posts only `{"version":"v1.2.0"}`: three numbers of one to five digits, without a leading zero. The charger builds the address from fixed text, the version and its own chip. No address ever comes from a request, so the route cannot be used to reach another host.

An older version that is still on the site can be asked for by hand. Accepted: the same installer can send any file.

### D3. Same path as the upload

`POST /api/v1/installer/firmware/download`. The request stays open until the end and answers what the upload answers. So: no new task, no job to follow, no new state.

Two loops around one shared structure, and no trait. A common source of bytes would have to hide the headers, a size not known yet and a restart inside a sector, and would put the loop twice in the image.

```rust
struct Ready { upload: Upload<'static>, live: Live, reserve: usize, resume: ResumeToken }
/// PIN, hold, proof of the pause, MQTT's memory.
async fn ready(api: Api, check: UploadCheck, admitted: Held<'static>) -> Result<Ready, ApiError>;

struct Image { /* block, size once known, parser, progress, received, filled, offset */ }
impl Image {
    fn new(ready: &Ready) -> Result<Image, ApiError>; // takes the work block
    fn announce(&mut self, total: u32, ready: &Ready);
    fn room(&mut self) -> Result<&mut [u8], ApiError>;   // upload
    fn sector(&mut self) -> Result<&mut [u8], ApiError>; // download: headers and range
    /// Parser, identity before the first erase, sector to `config` once full.
    async fn got(&mut self, n: usize, ready: &Ready, asked: Option<&Version>) -> Result<(), ApiError>;
    fn written(self) -> Result<Written, ApiError>; // frees the block
}
async fn switch(ready: Ready, written: Written, buf: &mut [u8]) -> Result<(Reply, Held), ApiError>;
// upload: `announce(Content-Length)`, then
while !image.complete() { let n = read(image.room()?).await?; image.got(n, ..).await?; }
// download: `Memory::take`, then `Image::new`, in one step without a wait
while !image.complete() {
    // one connection: name, TCP, handshake, then ranges until it fails or the image is whole;
    // the first range gives the size to `announce`
    let ended = site.connection(&mut socket, records, &ready, &mut image).await;
    tls::reset(socket).await;
    // refused image: the end; lost connection: `Attempts::failed` says whether another one follows
}
```

- **Two boxed futures**, one per route: in a single one, every upload would pay for the connection's state.
- **`Upload` loses its size.** `Upload::fits` checks a size against the slot, for the admission of the upload and for the first range.
- **Order of the refusals**: Host and Origin, path and method, framing, size of the body, `application/json`, body, session or lockout, `clock_not_set`, then those of the upload.

| Always true | Checked in |
|---|---|
| The parser is given whole ranges only: a cut has nothing to undo | 2.4, 4.1 |
| The socket ends first, then `Memory`, both before the switch and before MQTT's token. Otherwise MQTT would open a 13th socket, and the unit would reset (`m6-tls-client` A28) | 3.2, 4.1 |
| The hold and MQTT's token drop last, on an error too: `ready` is declared before `Memory` and `image` | 3.3, 4.1 |
| Nothing is erased before the size, the chip, the project and the version are checked | 2.3, 4.1 |
| The hold outlasts the download and the restart: about 380 s, against 400 s (D4b) | 2.4, 4.2 |
| No opening starts while an Off waits to be stored, nor once a restart or a factory reset is asked | 2.4, 4.1 |

### D3b. The page follows the charger, not the request

A phone or a reverse proxy may give up on a request without an answer for a minute. So the page concludes from the state, for its own update as for one that another page started:

| What the page says | From |
|---|---|
| An update is running | `closed_gates` has `firmware_update`: the connection is covered too, before any size is known |
| Its progress | `firmware_update` |
| It succeeded | `info.build` is the version asked for |
| It did not complete | The page has seen the gate closed, then open again with the former version. The state has no reason to give |
| No update is running | The gate was not seen closed within 10 s of the request. The page offers to try again |

**After an answer that ends its own request, the page ignores a gate still closed until it has seen it open once**, 10 s at most: Nova opens it about a second after the answer (read on the 4 MB board, 2027-01-01), and the reason of the failure would be replaced by "did not complete". `update_in_progress` is the exception: another update does run, and is followed at once.

A network error, or an answer that is not Nova's (504 of a proxy), means "request lost", never "update failed". The page closes its event stream while its request lasts, as for a file, and opens it again if the request is lost.

### D4. Ranges of one sector

`Range: bytes=n-m` on one connection kept open. One range is one flash sector, the last one is asked with its exact end. The answer is read into the sector buffer, free at that time: record after record until the empty line, 4,096 B at most, then the headers are read in one piece and the bytes that follow are moved to the front. So there is no second buffer, and no parser that remembers.

Accepted: status 206, `Content-Range` with the expected start and an unchanged total, `Content-Length` equal to the range, no `Transfer-Encoding` nor `Content-Encoding`. Names of headers are read without regard to case, the others are skipped. The status is judged before any further read, since the rest may be too large to receive (B12): 404 gives `not_published`, any other answer `http`, and so do a record too large and bytes after the range.

### D4b. What is tried again

| | |
|---|---|
| Before the first range is received | Nothing: the first failure ends the update. A user without Internet knows within 40 s, not after three tries |
| Never | Certificate refused, answer other than the one expected |
| After the first range | Name not found, connection or handshake that fails, cut, 10 s without a record, no memory for the handshake |

Then Nova waits 2 s, and longer while the station has no address or while a change of the user is due or being stored (`user_write_due`, `OP_IN_FLIGHT`). None of this is an opening. **A change that is still to be stored after 10 s in a row ends the update with `busy`**, before the first range as after it: a write that keeps failing would otherwise keep the charge paused for the whole 300 s. Nova then resolves the name again, connects, and asks for the same range. Three openings in a row without a range end the update, and so does a cut on the tenth in all: a site that closes after each range would otherwise cause hundreds of openings, each one delaying an Off (`m6-tls-client` D1b).

Bounds: 10 s for the name, for the connection and for a read, 5 s for a request to leave, the 15 s of the handshake, 300 s in all. The 300 s are real time from the moment the download could open its first connection, with the wait for an Off to be stored, the flash calls and every wait included: each wait of the network is cut at what is left of them. A flash call under way ends normally, and once the last byte is there the switch goes on.

| From the hold to the restart, at worst | Seconds |
|---|---:|
| Proof of the pause, MQTT's memory | 3.5 |
| Download | 300 |
| Last flash call with a store of the user in between, final check | about 10 |
| Restart: 3 s after the switch, then `UNATTENDED_RESTART_WAIT_MS` | 63 |
| **Total**, against `HOLD_MAX_MS` = 400 s | **about 380** |

Measured on the emulator (4.2, 2027-01-01): a download of 240 s has its hold 243.0 s old at the switch and 244.0 s at the restart, a normal one 84.8 s and 85.8 s. What is not the download takes about 2 s, so one of 300 s followed by the 60 s of waits stays within the 400 s.

| Off, until it is stored (emulator, read cache at 0 lines; limit 5,000 ms) | Two cores | One core |
|---|---:|---:|
| While sectors are written, by the store that collects | 729 ms | 686 ms |
| The same, other stores | 74 to 89 ms | 71 to 91 ms |
| Given while the signatures of a reopening are computed, by the store that collects | 1,337 ms | 1,293 ms |
| The same, other stores | 673 to 684 ms | 680 to 691 ms |

The computation holds core 0 in one go: a command that arrives meanwhile is read at its end. The emulator computes faster than the board (500 ms against 932 ms, `m6-tls-client` 4.1), so the board decides for these two lines.

**A restart or a factory reset ends the download.** It looks at `restart::requested()` and at the latch of the reset during each wait, before each opening and before each range, and ends with `busy`. Otherwise a handshake could keep core 0 while an Off has only the 10 s of the restart to be stored. The hold then opens before the reset, which starts no charge: the resume waits 30 s, and the hand-over note covers that time. The upload does not change: it goes on until the reset.

Each failure ends the connection and aborts the socket; the next one uses the same memory. The connection is not closed at the end, only aborted: the whole answer is there.

### D5. Memory

Figures of `m3-vehicle-data` on the classic board, MQTT given up, reserve of today. "Download" is `Memory`, 10,240 B, and a request about 2,000 B larger than that of an upload (estimate):

| Event streams open | Free | Reserve and work block | Left | Download | Rest |
|---|---:|---:|---:|---:|---:|
| 1, pause proven | 82,136 | 50,784 | 31,352 | 12,300 | 19,000 |
| 2, pause proven | 75,384 | 50,784 | 24,600 | 12,300 | 12,300 |
| 1, not proven | 82,136 | 63,072 | 19,064 | 12,300 | 6,700 |
| 2, not proven | 75,384 | 63,072 | 12,312 | 12,300 | none: may be refused, `busy` |

`m6-ap-memory` adds about 15,000 B of free heap while the access point is off, so the last line should pass too. The page that asks has closed its own stream (D3b): the streams counted here are those of other pages.

Lowest free heap during a download on the emulator, three signatures per handshake (4.2, 2027-01-01). It is sampled once per second and when the box of a handshake is taken, so a shorter dip can be missed:

| Event streams of other pages | Two cores | One core |
|---|---:|---:|
| 1 | 60,968 B | 56,480 B |
| 2 | 54,044 B | 49,556 B |

The main stack reached 23,344 B of 24,576 B, and the longest gap between two RAPI frames 1,032 ms of 2,000 ms.

**While the access point is still up after a first setup**, the emulated esp32s3 refused a download with `busy`: 44,604 B left, 45,208 B needed. To be read on the classic board in 6.1.

The admission adds `Memory` to what an update needs. The box of the handshake, 1,776 B, is not counted: it is taken down to the HTTP floor and freed before the next sector.

### D5b. Stack

`m6-tls-client` D5 gives 23,616 B of 24,576 B, with its test route in the place of the update. Added up again with the real download (2026-12-31): **23,408 B in the release image, 23,536 B in the test image**. The board read 544 B more than the sum with the test route (24,160 B), so about 23,950 B are expected from a release, to be read on the board in 6.1. To keep it: one function opens every connection, the first one and the next ones; the headers and the request are handled by plain functions, never inlined. If it passes the limit: one intermediate certificate for this use instead of two, which is enough for GitHub (22,128 B).

Read on the 4 MB board during whole downloads from a local P-384 site, two event streams open (2027-01-01): main stack 23,280 B, lowest heap 49,824 B, RAPI gap 1,096 ms, a collecting Off stored in 900 ms. 1,595,184 B in 96 s on one connection, restart 96 s after the hold began, new image kept.

### D6. What makes an image trusted

The server is verified by TLS. The image must then be whole (SHA-256 of the format), made for this chip, be Nova, and carry the version asked for after its `+` (B7). This is the trust of the update by file, plus the origin.

**No signature of our own** (owner). It would protect against someone who takes over the GitHub account. The signing key would have to live outside GitHub, and be used by hand at each version: kept in the workflow, it falls with the account. It could be added later without a change of the addresses.

### D7. Without the charger's own download

The page could read the image from the same site (B2) and send it as a file: no TLS, no memory, about 200 B of page. The difference: the page must stay open and the phone needs Internet and the charger at once, and Home Assistant could not start an update later. Not chosen, since the request is a download by the charger. It is the way out if the download does not fit in memory or stack.

### D8. The release image gets TLS

`tls.rs` leaves `test-hooks`. The release limit becomes 1,572,864 B, the one already set for an image with TLS, and the limit without TLS goes away. The client takes static RAM (912 B in the test image, `m6-tls-client` A2, part of it for the test route), which the heap gives. Measured after 3.3 (2026-12-31): 1,547,056 B, so **25,808 B are left** for the page of group 5 (3,072 B at most) and `m6-mqtt-tls`. The image of the ESP32-S3 is about 20,000 B larger; it only runs in the emulator, so its `release` takes the limit of the test images, 1,769,472 B.

### D9. Another site for the tests

Test images only: `POST /debug/update-site {"address","port","authority"}` sends the next downloads to a local server, with a test authority. The name checked and the path stay those of the release. A release image has neither the route nor the authority.

No test image carries a version `vX.Y.Z` (B7). A tool of the tests writes one in the descriptor of a test image, then the checksum and the SHA-256 again.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Press | No Internet for the phone, or bad `latest.json` | The page says that it cannot check; sending a file stays |
| Admission | Charge, PIN, unconfirmed image, other update | Same refusals as the upload; nothing fetched |
| | No clock | 409 `clock_not_set`, no hold |
| Hold taken | Pause not proven and heap too low | 503 `busy`, hold released, MQTT back |
| Memory | TLS memory or work block refused | 503 `busy`, hold released, MQTT back; nothing erased |
| First opening | Name, certificate, network | 502 `download_failed` with its reason, at once; nothing erased |
| First range | Version not published (404) | 502, reason `not_published`; nothing erased. The cache may be 600 s late |
| | Larger than the slot | 413, nothing erased |
| | Heap checked again for the update itself, too low (`ota.rs`, `start`) | 503 `busy`, hold released, MQTT back; nothing erased |
| | Not Nova, other version | 422 `invalid_image`, reason `version`; nothing erased, the descriptor is in the first 4,096 B |
| | Other chip | 422, reason `chip`; nothing erased |
| Next ranges | Cut, silence | Resumed at the same sector with the same memory (D4b); then 502 with the reason of the last one |
| | No memory for the handshake | The same; 503 `busy` if it is the last one |
| | Other answer, total changed, wrong range | 502 `http`; the slot is partly written, the running image is not touched |
| | Total false from the start | Refused by the parser, reason `length`, before the switch |
| | Empty record from the server or from someone on the path | Restart of the Wi-Fi board with `embedded-tls` 0.19.0; the previous image starts |
| | Connection closed by the site again and again | At most 10 openings, 2 s apart, then 502 with the reason `tcp` |
| | Wi-Fi lost | Waits for the address, then goes on; 502 after 300 s. After 60 s the access point starts. Its addresses fit in the memory left, its page may not until the update ends |
| | Vehicle plugged in, resume, start of a slot, badge | Stays paused, the update goes on; the usual rules decide after it |
| | Off by the user | Stored between two sectors or before the next opening. Within 5000 ms, also while a connection opens (B17): the controller is already paused |
| | MQTT away, 300 s at most | As during an upload. Readings get too old: the fallback applies to a charge already paused, then the usual recovery. A received power limit stays in force: a change sent meanwhile without retain is lost. So are the commands and the overrun signal |
| | Controller that restarts alone | Paused again. Its boot lock stays until the end of the update, by design (`charge-control`). After a success the new image then keeps the charge as a user pause, as after an upload |
| | Client gone, request lost | The update goes on (B6), the page follows it (D3b) |
| | Second update | 409 `update_in_progress` |
| | Factory reset asked | Accepted, as during an upload (B15): the download ends, the settings are erased, the running image starts again. From the button of the board: ignored |
| | Restart asked, also just before the download | Accepted (B15): the download ends, an Off is stored first, the running image starts again. After the switch, the new one |
| | Nova's own restart after a first setup (B18) | Waits for the end of the update, by file too |
| | Power cut: sector, `otadata`, or first 30 s of the new image | The previous image starts in all three |
| End | Checksum wrong | 422, no switch |
| After the switch | New image does not start | Returns to the previous one by itself |
| Publication | Build, `help:` or limit wrong | No release, the site does not change |
| | The site fails after the release | The release page is there, the site stays on the former version; run the workflow again |
| | Two tags close together | Each run writes the whole site from the releases: the last one is complete |
