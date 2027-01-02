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
| B7 | The version in an image is `0.0.0+` and the tag of its clean commit, `v1.2.0`, or the 7 characters of the commit without a tag. `info.build` is the second half. A test image has the commit there, with a suffix for some: without one, it has the name of a development version | `build.rs`, `export_version`; `revision.rs`; `Cargo.toml`; `src/http.rs`, `split_version` |
| B8 | The UI is 131,057 B of 131,072 B | build of `9046623d` |
| B9 | Pages is enabled on the repository, source GitHub Actions, HTTPS enforced; the repository is public, without any release. Its `github-pages` environment accepts the branch `main` only: a workflow started by a tag cannot deploy | GitHub API, 2026-12-31 |
| B10 | A file of a release page starts at `github.com` (B1), which redirects to `release-assets.githubusercontent.com`. That second host has the RSA chain of B2 and serves ranges. Neither answer has an `access-control-allow-origin`, so the charger's page cannot read the file or its address either. `api.github.com` has the P-384 chain too | `openssl`, `curl` on another project's release, 2026-12-31 |
| B11 | With 2,048 B of TCP reception, headers and a range (about 4,900 B) take about 3 round trips. The 367 ranges of a 1,500,000 B file take 165 s of the 300 s at a round trip of 150 ms; the rest is for the flash. Not measured on a board | calculated; 31 ms from the board to GitHub, `m6-tls-client` A23. The site takes 367 ranges in a row on one connection: 1,503,232 B in 3.2 s from a PC, headers of at most 677 B, 2026-12-31 |
| B12 | Records seen from Pages. 206: the headers alone (about 790 B), then 4,113 B, or 3 records of about 1,395 B. 404: the headers alone (646 B), then 9,115 B of page. 200: the headers alone, then records of 16,401 B. 416: headers only | `openssl s_client -msg`, 60 ranges on one connection, PC, 2026-12-31 |
| B13 | During an upload the page closes its event stream and reads `/state` once a second. Nothing else in the page reads `firmware_update`: a page opened again shows nothing | `connection.svelte.ts`, `beginUpload`; `api.ts`, `watchUpload` |
| B14 | `firmware_update` is null until the size is known. The gate `firmware_update` is in `closed_gates` as soon as the PIN is accepted, for 400 s at most | `src/ota.rs`, `ProgressShown`; `HOLD_MAX_MS`, `evse-core/src/charger/types.rs` |
| B15 | A factory reset and a restart asked over the API are accepted while an image is being received. The switch is then refused `busy` while the reset holds its latch | `crates/api/src/reset.rs`, `begin`; `queue/installer.rs`, `accept_restart`; test `the_switch_is_refused_while_a_factory_reset_holds_its_latch` |
| B16 | A workflow started by `workflow_run` runs on the default branch, whatever started the first one | GitHub's documentation, 2026-12-31; to be seen in 1.1 |
| B17 | A proven hold keeps the reserve without the 24 hot cache lines, where an Off is stored within 5000 ms, not 1000 ms | `src/ota.rs`, `HEAP_RESERVE_HELD_BYTES`; `firmware-update`, "Off during a held update with a starved cache" |
| B18 | Nova's own restart, 300 s after a first setup, does not look at the update: it would cut one. The other one, when the store gives no verdict on new Wi-Fi settings, still does: the update is lost, nothing else | `src/wifi.rs`, `take_restart_due`, called before `set_held` |
| B19 | A published release that cannot be changed: its tag and files are locked. Its title, its notes and its prerelease mark can still change. It can be deleted, and its number can never be used again | GitHub's documentation, "Immutable releases", 2027-01-01 |
| B20 | The tags `v*` of this repository can be neither moved nor deleted, by anyone. Creating one is not restricted: the rules are `deletion`, `non_fast_forward` and `update` | GitHub API, rule set of 2026-12-23, without exception, 2027-01-01. That the workflow's own token may create one: to be seen in 1.1 |
| B21 | The limit of 10 builds of a site per hour does not apply to a site made by a workflow of its own. Runner minutes are free in a public repository | GitHub's documentation, 2027-01-01 |
| B22 | `schedule` runs on the default branch only, and may start hours late (01:30 asked, 07:31 to 08:41 seen). It stops after 60 days without activity. Starting a workflow by hand needs the right to write, and may name any branch | GitHub's documentation; `gh run list`, 2026-12-27 to 2027-01-01 |
| B23 | A pull request of a fork runs in this repository with its own copy of the workflows, `ci.yml` included: it can leave there a run and an artifact of any name. So an artifact is found through its run, never by its name | `ci.yml`, `on: pull_request`; GitHub's documentation |
| B24 | In one concurrency group, a waiting run is replaced by a newer one. A called workflow sees the name and the branch of its caller: with the same group as its caller, it would cancel it | GitHub's documentation, 2027-01-01 |
| B25 | An artifact is kept 90 days at most in a public repository | GitHub's documentation, 2027-01-01 |
| B26 | The push workflows run 4 emulated scenarios (1, 2, 3 and 6) and no update test. The update, hold and rollback tests are in `nightly.yml` only, which also runs the whole suite: about 75 min | `firmware.yml`, `smoke-pr`; `nightly.yml`; `gh run list` |
| B27 | **`nightly.yml` succeeded once in its last 10 finished runs** (27 to 31 December 2026), most often for 1 test in several hundred, not in the same shard each time. Whether these tests or Nova were wrong was not looked into | `gh run list`, `gh run view --log-failed`, 2027-01-01 |
| B28 | The version of the descriptor has 32 bytes. What is longer is cut without an error. Nova, the page and the crate all stop at 32 bytes without a final zero | `esp-bootloader-esp-idf` 0.7.0, `str_to_cstr_array`; `nvs-map/src/app_image.rs`, `c_str`; `firmware.svelte.ts`, `printable` |
| B29 | An image refuses every time earlier than that of its own commit. With a commit time in the future, it has no clock until then: no schedule, no TLS, so no update by itself | `config/src/clock.rs`, `parse_reply` (`Implausible`); `build.rs`, `BUILD_UNIX_S` |
| B30 | `git describe` with `--match 'v[0-9]*-beta.*'` finds a beta tag and leaves `v1.0.0-rc1` out; `v1.0.0` on the same commit is found first by the present rule. `github.com/…/commits/<7 characters>` answers | tried, 2027-01-01 |
| B31 | The token of a workflow cannot create a release on a commit whose `.github/workflows/` differs from that of the default branch: 404 or 403, and no setting allows it | GitHub's documentation, REST, "Create a release", 2027-01-01 |
| B32 | A run can be started again for 30 days, on the same commit; starting the failed jobs again also starts those that wait for them | GitHub's documentation, 2027-01-01 |
| B33 | What an image does with the settings of a newer one. Option that it does not know: ignored, without a warning; an option is never a limit, a permission or an Off. Record of the user, the installer, the system or the credentials in a newer format: unreadable. It then takes careful values (Off and 6 A, or a maximum of 0 A), cannot be updated nor change its installer settings, and **is never confirmed: the next restart brings the newer image back**. Another record in a newer format (MQTT, RFID, vehicle): that function stops, and the image is confirmed | `config` spec; `config/src/record.rs`, `gates_image_mark`; `firmware/esp32/src/validity.rs`; `manager.rs` |
| B34 | `localeCompare` with `numeric`, and a `~` added to both versions, puts `v1.3.0-beta.10` after `-beta.9`, and both before `v1.3.0` | Node and Chromium, 2027-01-01; Firefox and WebKit: in 5.4 |

## Decisions

### D1. GitHub Pages, one host

| Address below `https://kipk.github.io/openevse-nova/` | Content |
|---|---|
| `latest.json` | One entry per channel (D1c), left out when the channel has nothing: `{"stable":"v1.2.0","beta":"v1.3.0-beta.2","development":"1a2b3c4"}` |
| `firmware/v1.2.0/nova-esp32.bin` | The update image of that version; also `firmware/v1.3.0-beta.2/…` and `firmware/1a2b3c4/…` |

One host, one certificate profile, no redirection, no address to keep. A published file never changes: a new version is a new address, so the cache cannot mix two images. One file for the three channels: the page reads it once, and a change of channel asks nothing more.

*Rejected*: the charger reading the release page itself (B1, B10: possible since P-384 is accepted, `m6-tls-client` D2. But it takes two connections, a redirection with a signed address of 950 B and 5.8 KB of headers, for the same result; it is the way out if Pages stops being usable); `raw.githubusercontent.com` (images in the git history); a server of our own.

### D1b. Two workflows: the release, then the site

**Release**, started by hand on `main` with two inputs, the version and the commit. Nobody pushes a tag: one that would be refused afterwards would stay for ever (B20). A first job checks, then builds with read access only and without a cache, the tag being set in its own copy of the repository. A second job, alone allowed to write, creates the release page with the update file and two USB files (D1e), marked as a prerelease for a beta. **The tag is created by this last step**, so a refusal leaves nothing behind. One release runs at a time. It is refused when:

| Refused | Why |
|---|---|
| The form is not one that a charger asks for (D1c), or it is a commit | Nobody could install it |
| The commit is not on `main`, or has no successful run of all the tests (D1d) | |
| The commit time is later than now | The image would refuse the time of every server (B29) |
| The number is not higher than every `v*` tag, or the commit does not hold that of the highest one | Every version comes from `main`: `v1.0.1` after `v1.1.0-beta.1` would bring the beta to the users of stable as a small correction. The tag of a withdrawn version counts |
| A stable version whose commit has no published beta of the same number | It was not tried on a charger as a version. `v1.0.0` is a beta `v1.0.0-beta.N` that did well, on the same commit |
| The workflows of the commit differ from those of `main` | GitHub would refuse the last step (B31). Run the tests on a newer commit |
| The build does not print `help: <version>` | The image would not be the version asked for |

These rules are in `tools/release.sh`, tested on a scratch repository.

**Site**, after a successful release or run of all the tests, or by hand. It builds nothing and remembers nothing: it makes the whole site again from the releases and the development images (D1d). So a failed run is simply run again, and a waiting run replaced by a newer one (B24) loses nothing. It refuses a file whose descriptor does not carry, after its `+`, the version of its address. No image enters the history of the repository.

**To withdraw a version, delete its release**, then run the site by hand. Its file is then nowhere, the release page included. Its tag stays, so its units keep their help, and its number is never used again (B19, B20). **To withdraw a development version**, put `main` right first (revert), else the next night publishes the same fault again; then delete the runs of that commit and run the site. **A withdrawn beta is often a development version too**: the release alone does not take that one away. If the fault is in the code, do both. The channel then names the version before, which the page offers as a possibly older one.

*Rejected*: marking a release as a prerelease (a beta is one); a list of withdrawn versions in the repository (one more rule, and the release page still offers the file).

The site is a workflow of its own, started by `workflow_run`: it then runs on `main`, which alone may deploy (B9, B16), for the two that start it. Its condition and its concurrency group look at the same things, so that a run of a fork never takes the place of a waiting one.

### D1c. Three channels

| | Stable | Beta | Development |
|---|---|---|---|
| What | The highest `vX.Y.Z` | The highest of `vX.Y.Z` and `vX.Y.Z-beta.N` | The last commit of `main` that passed all the tests |
| Name | `v1.2.0` | `v1.3.0-beta.2` | `1a2b3c4` |
| Release page | Yes | Yes, prerelease | No |
| On the site | The 2 highest | The 2 highest betas | The images of the last 2 runs |

**Names.** N goes from 1 to 99, without a leading zero: the longest version then fills the 32 bytes of the descriptor exactly (B28). `v1.3.0-beta.2` is lower than `v1.3.0` and higher than `v1.2.9`. A development version has the name that its image has today, the commit in exactly 7 characters. The charger accepts these three forms and no other. None has a `/` or a `%`, so the address is still made of fixed text (D2), and the check of the image is unchanged.

**The page offers the version of the channel as soon as it is not the one that runs**, older or not (owner, 2027-01-01). It says "This version may be older" unless both are numbers and the one offered is higher. A commit has no order, so a development version on either side always gives the message: it may be older after a withdrawal, or beside an image built by hand.

**What an older version does with newer settings** is already decided, and careful (B33). It never charges more than it should because a record cannot be read. If it cannot read the essential ones, it does not stay: Nova has to be restarted, and the newer version comes back. Two things are corrected before the first publication, since an older image in the field cannot be: it replaces the unreadable user record by Off and 6 A within a second, so the newer version comes back without its schedule and its limit (2.7); and a power cut while it tidies a storage that holds a kind of record it does not know can make the storage read-only (2.8). An option that it does not know is ignored without a word: the page says to check the limits and the protections, the help and the guides say to download the settings file first. That file is sure to serve again only on the newer version: an older one refuses it whole if it names a section or a field that it does not know (`web-ui` spec, restoration). Nothing older than the image that refuses a clear connection with `tls` on is ever published (`m6-mqtt-tls` D3).

**Nothing is stored in the charger.** The page starts on the channel of the running version: `-beta.` is beta, another number is stable, any other build is development. After `v1.3.0` a beta tester is on stable, and chooses beta again for the next one.

**The cache of 600 s.** The page may read a `latest.json` ten minutes old, and a download lasts up to 300 s. Two of each are kept, so the version named before the last publication can still be fetched, and a download under way goes on. Two development versions are at least one run of the tests apart (about 75 min, B26). A page left open longer gets `not_published`: a new press finds the next one. The site holds 6 files, about 9.3 MB of 1 GB (B4).

*Rejected*: an order between commits and versions by the time of the commit (a field in the API, for a refusal that the owner does not want); a rolling prerelease for development (its files cannot be replaced, B19); a channel stored in the charger.

### D1d. What may be published

An image goes to chargers that handle mains voltage. So **one rule for the three channels (owner, 2027-01-01): only a commit of `main` for which one run had every test pass.** That run is `nightly.yml`, started each night or by hand. It gets three jobs:

- **The checks of `ci.yml`**, called as they are. Its group keeps a prefix of its own, `ci-`, before the name of its caller (B24).
- **`check-guard.sh` and the clippy of the firmware**, which only the push runs today.
- **The development image**: `release esp32`, built last, when every other job has passed, from the run's own commit and without a cache. Only `nova-release-esp32.bin` is kept, as an artifact, for 90 days (B25). The build fails if its name is not the commit in 7 characters, or if its commit time is later than now.

So **the commit tested, the one named, the one tried on a charger and the one that becomes a version are the same**. A day of documents only gives a new name to the same code: accepted.

The site takes the artifacts through their runs (B23): workflow `nightly.yml` of this repository, branch `main`, started by `schedule` or `workflow_dispatch`, conclusion `success`, at most two attempts. The same question, for one commit, opens the door to a version. **Exception: a development image by hand (owner, 2027-01-01).** `development.yml`, which makes the image for `nightly.yml`, can also be started by hand on `main`. It publishes without the tests, to try something on a board at once, first of all the download itself. The site takes its runs under the same conditions, and the newest of both names the channel. A beta or a stable version still asks for the run of `nightly.yml`, so an untested commit never becomes one.

A pull request, a fork or another branch fails at least one of these conditions, and the site's own code is always that of `main` (B16). Beyond two attempts, a test that passes one time in three would open the door: a new run is needed.

*Rejected*: development after each push. Its checks run 4 scenarios and no update test (B26), and an image that cannot update itself any more needs a USB cable.

**What these tests do not show.** They run test images on an emulated chip: the very bytes of `release esp32` first run on a board, and no vehicle is charged. The page says it for beta and development. The owner installs the development version on a charger before its commit becomes a beta or a stable version.

**Before the first publication**: the night run is red nine times out of ten (B27). Each of these failures is explained first. The rule is not softened for it: a wrong test is corrected, not skipped.

The repository never gets a custom domain, nor does a user site `kipk.github.io`: the redirection it brings would stop every charger. A fork that runs these workflows fills its own site, which no charger reads.

### D1e. One update file, two USB files

`build.sh release esp32` makes three files from one ELF:

| File | For |
|---|---|
| `nova-esp32-<version>.bin` | Every update, on both boards: an update never touches the bootloader nor the partition table |
| `nova-esp32-<version>-usb-4mb.bin` | First installation by USB, 4 MB board (`partitions/min_spiffs.csv`) |
| `nova-esp32-<version>-usb-16mb.bin` | The same, 16 MB board (`partitions/openevse_16mb.csv`) |

A USB file is the whole flash: bootloader, partition table, Nova, and blank bytes up to the end, so nothing of the former firmware stays. The flash size is in the header of the bootloader, and Nova trusts it: a 16 MB table under a header of 4 MB would leave the data partition unused. So the build reads both back from each file, and fails if they are not those of the board.

**An update by USB that keeps everything** (2027-01-02). `erase-region 0xe000 0x2000`, then `write-flash 0x10000 nova-esp32-<version>.bin`: both tables have `otadata` and `ota_0` there. **It works, whichever slot the former version ran from.** With `otadata` blank and no factory image, the bootloader starts `ota_0` and writes an entry for it, state valid, so Nova finds a confirmed image: no trial of 30 s, no way back to the former one, and the next update goes to `ota_1`. The settings (0x9000), the certificate, the languages and the history are outside the two ranges. Tried in the emulator, 4 MB table, with settings, mode Off, a certificate and two languages: from `ota_1`, from `ota_0`, with a power cut 40 s later, then an update from the page. Everything was kept [L2, `test esp32s3`; the bootloader is the one in our USB files, a board that still has another one is not tried].

| Case | Result |
|---|---|
| The former version ran from `ota_1`, and `otadata` is not erased | The former version goes on, without a word. So the erase is never optional |
| Cable out during the write, `ota_1` holds a version | That version starts, confirmed, with its settings. Do both commands again |
| The same, and `ota_1` is empty (never updated from the page) | Nothing starts until the file is written. The settings are kept |
| The USB file (`-usb-`) is written at 0 instead | First installation: everything is erased |

**The wrong file.** A 16 MB board with the 4 MB file works as a 4 MB one, and only USB changes that. A 4 MB board with the 16 MB file cannot be written whole: `esptool` refuses a file larger than the flash (read in the code of 4.8.1 and 5.7.0). The guide gives the command that tells the size.

### D2. The page asks, the charger fetches

The page reads `latest.json` on a press and posts only `{"version":"v1.2.0"}`: three numbers of one to five digits, without a leading zero, with `-beta.` and a number from 1 to 99 or nothing behind; or 7 characters among `0` to `9` and `a` to `f`. The charger builds the address from fixed text, the version and its own chip. No address ever comes from a request, so the route cannot be used to reach another host.

### D2b. The page

The list **Versions** (Stable, Beta, Development) above "Check for updates", with the "?" that the button had. Its texts:

| | English | French |
|---|---|---|
| The channel has the running version, or none | No other version in this channel. | Pas d'autre version dans ce canal. |
| A version is found | Version: {version} | Version : {version} |
| It is a beta or a development version | Test version, tried little or never on a real charger. | Version d'essai, peu ou jamais essayée sur une vraie borne. |
| It is not known to be newer | This version may be older. Check your limits and protections afterwards. | Cette version peut être plus ancienne. Vérifiez vos limites et vos protections après l'installation. |

When both apply, both are shown, one under the other: one text made of the two costs 29 B more. "What's new" leads to the release page, or to the list of commits for a development version. The help and the guides of a beta are those of its tag. Those of a development version are those of `main`, as today.

**Size, measured on a copy of the branch (2027-01-01, the measure of the gate): +463 B**, 133,030 B. The limit is now **134,656 B** (owner, 2027-01-01): 1,626 B left, of which `m6-mqtt-tls` needs about 1,575 B (tasks 0.3). **About 50 B remain for both.**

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
| Proof of the pause 3, MQTT's memory 2 (`m6-mqtt-tls` D6), heap borrowed by a store of the settings 1.5 | 6.5 |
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

**With the longer version and request** (26 bytes instead of 18, 142 instead of 134), 2027-01-02, with the languages and encrypted MQTT in the image: **21,712 B for an update, 20,576 B for a language**. Three builds of one tree differ by nothing but the version:

| | `74c98e0` | `v1.0.0-beta.1` | `v99999.99999.99999-beta.99`, the longest |
|---|---:|---:|---:|
| Image, `release esp32` (1,671,168 B at most) | 1,590,960 | 1,590,960 | 1,590,976 |
| Main stack, `release esp32` (32,768 B at least) | 32,848 | 32,848 | 32,816 |
| Image, `test esp32` | 1,641,648 | 1,641,648 | not linked |
| Main stack, `test esp32` | 32,784 | 32,784 | 32,752 |

No function takes more stack with a longer version, and the static RAM, where the futures of the requests are, is the same with a real beta. A version string of exactly 32 bytes, which only the longest name gives, goes to RAM: a constant of that size is placed there by the linker script of `esp-hal`. The release links with it. The test image, 16 B from its floor, does not: accepted, no test image ever has such a name.

### D6. What makes an image trusted

The server is verified by TLS. The image must then be whole (SHA-256 of the format), made for this chip, be Nova, and carry the version asked for after its `+` (B7). This is the trust of the update by file, plus the origin.

**No signature of our own** (owner). It would protect against someone who takes over the GitHub account, who can also publish in the three channels. The signing key would have to live outside GitHub, and be used by hand at each version: kept in the workflow, it falls with the account. It could be added later without a change of the addresses.

### D7. Without the charger's own download

The page could read the image from the same site (B2) and send it as a file: no TLS, no memory, about 200 B of page. The difference: the page must stay open and the phone needs Internet and the charger at once, and Home Assistant could not start an update later. Not chosen, since the request is a download by the charger. It is the way out if the download does not fit in memory or stack.

### D8. The release image gets TLS

`tls.rs` leaves `test-hooks`. The release limit becomes 1,572,864 B, the one already set for an image with TLS, and the limit without TLS goes away. The client takes static RAM (912 B in the test image, `m6-tls-client` A2, part of it for the test route), which the heap gives. Measured after 3.3 (2026-12-31): 1,547,056 B, so **25,808 B are left** for the page of group 5 (3,072 B at most) and `m6-mqtt-tls`. The image of the ESP32-S3 is about 20,000 B larger; it only runs in the emulator, so its `release` takes the limit of the test images, 1,769,472 B.

### D9. Another site for the tests

Test images only: `POST /debug/update-site {"address","port","authority"}` sends the next downloads to a local server, with a test authority. The name checked and the path stay those of the release. A release image has neither the route nor the authority.

No test image carries a version with a number, and none can reach the site: the run keeps the release image only (B7, D1d). A tool of the tests writes one in the descriptor of a test image, then the checksum and the SHA-256 again.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Press | No Internet for the phone, or bad `latest.json` | The page says that it cannot check; sending a file stays |
| Admission | Charge, PIN, unconfirmed image, other update | Same refusals as the upload; nothing fetched |
| | No clock | 409 `clock_not_set`, no hold |
| Hold taken | Pause not proven and heap too low | 503 `busy`, hold released, MQTT back |
| Memory | TLS memory or work block refused | 503 `busy`, hold released, MQTT back; nothing erased |
| | Heap short because a store of the settings holds its read cache | Waits for it, 1,500 ms at most, then 503 `busy` |
| First opening | Name, certificate, network | 502 `download_failed` with its reason, at once; nothing erased |
| First range | Version not published (404) | 502, reason `not_published`; nothing erased. The cache may be 600 s late, or the page was left open and the version is gone |
| | Larger than the slot | 413, nothing erased |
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
| Publication | Version refused, build or limit wrong | No tag, no release, the site does not change |
| | `main` changes its workflows while the release is built | GitHub refuses the last step (B31): no tag. Delete the draft if one is left, run the tests on a newer commit |
| | The release fails after its draft | No tag yet. Delete the draft, run it again |
| | A `v*` tag pushed by hand | It starts nothing. Its number is lost (B20) |
| | The site fails after the release | The release page is there, the site stays on the former version; run it again |
| | Release and night run end together, or two runs wait | Each run makes the whole site again: the last one is complete |
| | A test fails at night | No new development version, the site keeps the one before |
| | No successful run for 90 days | The artifact is gone (B25): development has no entry. Stable and beta are not touched |
| | Pull request or fork with a workflow, a run or an artifact of the same name | Not read (B23) |
| | Site published during a download | The file is still there (two of each). After a withdrawal it is not: 502 `not_published`, no switch |
| | Development version withdrawn without a correction of `main` | Published again the next night: the correction comes first (D1b) |
| | Nothing left to publish | The run fails, the site keeps what it has: unpublish it under **Settings** > **Pages** |
| Older version installed | Option that it does not know | Ignored: the message says to check the limits and protections |
| | Record of the user, installer, system or credentials in a newer format | Off and 6 A, or no charge; a car may start at plug-in if the manual start was asked for. Never confirmed: a restart brings the newer version back (B33), with its settings (2.7) |
| | MQTT, RFID or vehicle record in a newer format | That function stops: load shedding on its fallback, no badge accepted. To be set again |
| | Kind of record that it does not know, power cut during a collection | The records stay readable (2.8) |
| | Settings file made by the newer version | Refused whole if it has a field that the older one does not know: typed again by hand |
| | It does not start | Returns to the previous one by itself |
| Choice | `latest.json` older than the running version | The former version is offered, with the message |
| | Entry that is not a version | The page says that it cannot check |
