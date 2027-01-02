# firmware/esp32

Nova firmware for the classic ESP32 (`openevse_wifi_v1`, default) and the ESP32-S3 (L2 emulation):
`no_std` esp-hal + esp-rtos (Embassy) + esp-radio. The firmware has its own Cargo workspace.
See the [toolchain versions](../../spikes/TOOLCHAIN.md) and the [original prototype](../../spikes/fw-nostd/README.md).

The dual-core layout has been checked on the host (L1) and in emulation (L2).
Core 1 runs the control loop (`src/control.rs`):
the `uart_rx` task feeds a same-core pipe, the `control` task owns the `evse_core::Charger` and the RAPI TX, and the
cross-core statics live in `src/shared.rs`. Before core 1 starts it reads the partition table, classifies `nvs`
(formats only blank or upstream ESP-IDF data, or an upstream format cut short), loads the records through the `nvs-map` crate on
`ParkedFlash` and logs the configuration state; the `config` task owns the flash after that. Core 0 runs the `wifi`,
`sntp`, `mdns`, HTTP (`src/http.rs`: the v1 API, the embedded UI shell `ui/index.html`, the event stream, installer routes, OTA) and
supervision tasks (`src/watchdog.rs`, `src/validity.rs`, `src/restart.rs`), and the `mqtt` task (below). No build-time credentials. `test` and `emu`
images add the `/debug/...` hook routes (`src/hooks.rs`); a release image answers 404 there.

Badge reader (`src/rfid.rs`): the `rfid` task polls about every 250 ms, 5 s after a bus error.
Every classic ESP32 image for hardware (release and bench test) owns I2C0 and the PN532 on SDA GPIO21 / SCL GPIO22
(`cfg(rfid_driver)`, `build.rs`; 100 kHz, 50 ms per transaction); `esp32s3` and `emu` test images have a simulated
reader (`POST /debug/rfid`), an `esp32s3` release image none. The console says `rfid: badge presented, known: B`
(never a number), `rfid: the reader failed: ...` after 10 s without a completed poll and `rfid: the reader answers`.

Board button (`src/button.rs`): GPIO0, pressed = low, pull-up, sampled every 20 ms
by the `button` task. Every classic ESP32 image for hardware reads the pin (`cfg(button_driver)`, `build.rs`),
configured after start; the `esp32s3` and `emu` test images have a simulated level (`POST /debug/button
{"hold_ms": n}`), and `POST /debug/ap-window {"s":5..=300}` shortens the 300 s of the access point it opens. A hold
of 2 to 10 s asks for that access point. The console says `button: access point asked`, then
`wifi: access from the board`. The longer gesture (10 to 20 s, then 2 to 5 s) asks for a factory
reset without the PIN, taken only with the storage writable, the link up and no vehicle; a refusal is
`button: factory reset refused` with its reason.

Status LEDs (`src/status_led.rs`): every image runs the `led` task (what it shows is
`evse_core::status_led`); only the hardware release image drives the 14 WS2812 on GPIO17 through the RMT
(`cfg(led_driver)`, `build.rs`), since `esp32s3` and `emu` images have RAPI on that pin. Test images log
`led: test rgb=[r, g, b] brightness=N` for each colour of the start test, then `led: colour=C effect=E brightness=N`
at each change.

Text on the controller's display: the `led` task also makes it
(`evse_core::screen`) and leaves it with its time in `shared::SCREEN`; every control turn gives the link the screen
in force (the controller's own text once it is 10 s old), and the link sends what differs. Test images log
`screen: nova colour=N "first line" "second line"` or `screen: controller` at each change.

Wi-Fi (`src/wifi.rs`): the station joins the network of the stored `system` record
(retries back off 1 to 10 s, one per 60 s while a client is associated to the access point); with no stored
SSID, or after 60 s without a station, a WPA2 access point named after the hostname comes up (password: the
`provisioning` record, else `openevse`, read once at start and never logged) and stops when the station
connects. The decisions are `config::wifi::WifiPolicy` (host-tested); the task feeds it radio events. There is
no build-time or hard-coded network any more: L2 images get esp-emu's `myssid`/`mypassword` from
`nova-nvs provision --fixture l2` merged into the image (`tests/l2/ci-run.sh`). The access point has its own network stack
and DHCP server (`src/ap_dhcp.rs`), and the HTTP server answers on it (192.168.4.1). The station's DHCP client sends the stored hostname in option 12 (`src/net.rs`);
Nova takes no name from the lease.

Access: the route table of `api` says which pages give access to a route; the
installer may open pages (`PUT /api/v1/installer/access`, session and current PIN, stored with the PIN). Access,
Electrical installation and Safety have no page that can be open. `info` shows `open_pages` and `phases`. The hook
routes of bench images ignore open pages.

Setup network:
- Captive portal, on the access point only. Its stack answers every A query with 192.168.4.1 (`api::captive::dns_reply`,
  inside the `ap_dhcp` task) and nothing listens on port 53 of the station. A GET or HEAD whose Host is not the unit's,
  on a path outside `/api/` and `/debug/`, gets a body-free 302 (`api::captive::classify`, before `api::route`): the
  probe paths of Android, Apple and Windows go to `http://192.168.4.1/?portal`, any other path to `http://192.168.4.1/`.
  API paths, other methods and a missing Host keep the guard's 403. The device address allowed in Host and Origin is the
  one of the interface the request came through: 192.168.4.1 on the access point, the station address on the station.
- `POST /api/v1/installer/wifi-join {wifi_ssid, wifi_psk?}` on both interfaces, installer session (or the Network page open): 202
  `{join: n}`, then `info.network.join` is `joining`, `joined` or `failed` (`wrong_password`, `not_found`, `no_address`, `not_saved`, `failed`).
  Through the station the 202 leaves first (1 s grace, `JOIN_GRACE`) and then the link is cut; the connect is bounded at
  30 s. Nothing is stored on failure and the previous network is restored. A missing `wifi_psk` reuses the stored one
  only for the stored SSID. `PUT installer/system` refuses `wifi_ssid` and `wifi_psk` (400 `invalid_body`).
- After a join made through the access point the unit keeps the access point and restarts 300 s later, unless
  something restarted it before. That restart (and the one that follows a lost verdict) goes through
  `restart::request_unattended`: it waits for the configuration to settle (a pending Off is stored first), capped at 60 s.
- `test` images: `POST /debug/join-restart-delay {"s":5..=300}` replaces the 300 s for the restarts armed after it is
  set; `GET /debug/stats` adds `captive.http`, `captive.dns` (answers since boot) and `join.stage_worst_us` (longest
  join staging critical section).

Core layout (`src/cores.rs`, spike 2026-12-10): ESP32 chips older than v3.0 have errata CPU-3.10 (a DPORT read
on one CPU can corrupt a peripheral read on the other), which esp-hal does not work around. On those chips the
APP CPU is never started and the control turn runs on core 0 in its own esp-rtos thread at the highest priority
(12 KB stack from the heap, which the unused static core 1 stack joins); v3.0+ and the ESP32-S3 keep core 1. The boot log says which (`cores: Dual|Single`).
`build.sh` sets `ESP_HAL_CONFIG_MIN_CHIP_REVISION=100` on esp32 so v1.x boards boot at all. Test images can take
the single-core path on any chip with `-- --features force-single-core` (implies `test-hooks`).

MQTT (`src/mqtt.rs`): one `mqtt` task on
core 0 runs a `minimq` client (MQTT 5 by default, 3.1.1 by setting) over one station TCP socket, with the settings of the
`mqtt` record, in clear or, with the option `tls`, over TLS 1.3. It subscribes to the topics of the measurements, raw numbers (grid power, the current of L1, L2 and L3, voltage,
power limit, battery power, solar power), of the "limit exceeded" signal of load shedding, and of the car (state of
charge, range, remaining charge time, charge limit; all readings in `shared::MQTT_READINGS`) and publishes a minimal state under its base topic, with a retained
`online` / `offline` availability as last will. It never sends RAPI, queues a command or writes flash
(`crates/api/tests/mqtt_never_acts.rs`).
- Routes (`src/installer_path.rs`, installer session or an open page): the one `mqtt` record has two resources, each PUT keeping the
  other part. `GET`/`PUT /api/v1/installer/mqtt`: the connection and its status.
  `GET`/`PUT /api/v1/installer/measurements`: the eight topics, the topic and delay of the overrun signal,
  `use_retained`, `mqtt_state` and the readings. A stored
  PUT of either clears every reading and reconnects. `GET`/`PUT /api/v1/installer/vehicle`: the
  four topics of the car, a record of its own; a stored PUT clears the values of the car only and reconnects. The broker
  may refuse a vehicle topic without ending the session: `refused` names it. The same for the topic of the overrun
  signal, which only sets the last error. `PUT`/`DELETE /api/v1/installer/mqtt/certificate`, always with a session: the
  broker certificate (DER, 2048 B at most), in sector 30 of the `spiffs` partition. The `config` task stores it, one
  flash call per turn (`config_task::certificate_step`), and the session starts again.
- Encryption (`src/tls.rs`, `src/broker_certificate.rs`, change `m6-mqtt-tls`): with `tls` on, the broker is trusted under
  the stored certificate alone, or without one under the Let's Encrypt roots of the image. CONNECT follows that check, and
  nothing is ever sent in clear. The handshake needs the clock, unless the stored certificate is the broker's own. No
  encrypted attempt before the image is marked valid, nor for 5 minutes after a reset during one (a word beside the
  hand-over note in RTC memory). Errors: `tls_certificate`, `tls_handshake`, `clock_not_set`.
- Sockets: the station stack has 12 slots (`src/net.rs`): embassy-net's DNS and DHCP sockets, mDNS, the SNTP query,
  the MQTT socket and the 7 HTTP connection sockets.
- Heap rule: a session takes 2 × 1024 B of TCP buffers, the `minimq` buffer (512 B receive, 1024 B transmit) and its
  boxed future from the heap when an attempt starts, and frees them when it ends: 6,400 B in clear, 15,136 B
  encrypted and 3,760 B more during the handshake. It starts only if the heap keeps `HEAP_FLOOR_BYTES` after them,
  `HEAP_RESERVE_HELD_BYTES` for an encrypted one, and every allocation is fallible: a refusal is the `no_memory` error, never a reset.
  Disabled, down, in backoff or yielded, the task holds no heap. On esp32 its statics cost heap anyway (`MAIN_BYTES`).
- Upload yield: a firmware upload with its proof (the PIN matched, or the Firmware page is open) asks the session to end (abort, no DISCONNECT, so
  the broker publishes the will) and counts the session's bytes as free for its admission (`src/http/upload.rs`),
  which waits at most 2000 ms for them (`YIELD_WAIT`). The
  task then stays `yielded` until the restart after the update. After a refused or abandoned upload it attempts again
  once the upload's token and memory are gone (within 2000 ms; an upload abandoned during a sector write waits
  for the `config` task to drop its block). Readings keep their receive time.

## Build

```sh
source ~/.cargo/env && . ~/export-esp.sh
firmware/esp32/build.sh <release|test|emu> <esp32|esp32s3> [--nvs <image>]
firmware/esp32/check-guard.sh        # the guard and size-gate refusals: every command must fail, exit 0 when all do
NOVA_LINT=1 firmware/esp32/build.sh <kind> <chip>   # clippy -D warnings for that kind (CI also runs cargo fmt --check)
```

| Kind | Features | Use |
|---|---|---|
| `release` | none | the image that ships (hardware) |
| `test` | `test-hooks` | esp32s3 for L2, esp32 for bench hardware |
| `emu` | `test-hooks`, `emu-poll-rx`, `emu-console-uart0` | esp32, esp-emu only, **never flashed**: its console is UART0 = the controller's RAPI line on `openevse_wifi_v1`; every `$` is printed as `~` |

`build.sh` sets `NOVA_IMAGE`; `build.rs` refuses every other combination. Output:
`dist/nova-<kind>-<chip>.bin` (app image) and `.merged.bin` (bootloader + partition table + optional
`nvs` image, never in a release, + app, for esp-emu). `release esp32` also makes `.merged-16mb.bin`, and `check-usb.sh` reads back from both the
flash size and the partition table: they are the two USB files (`m6-github-update` D1e). The build limits are 1,671,168 B for `release esp32` and
1,769,472 B for the images that never ship: `test`, `emu`, and `release esp32s3`, which only runs in the emulator.
Use `NOVA_SIZE_GATE` to lower the limit for any image kind. `build.rs`
also fails when the embedded UI (`ui/*`, zopfli gzip, `ui_pack.rs`) exceeds 134,656 B and prints its size; the
same file is included by the host test `crates/api/tests/ui_budget.rs`. On esp32 `build.sh` sets `ESP_HAL_CONFIG_MIN_CHIP_REVISION=100` so the image
header accepts first-generation boards (ESP32 v1.0, esp-hal defaults to v3.0); not on esp32s3.
`.cargo/esp-config.toml` makes the linker refuse a core-0 stack below 32 KB. On esp32 that stack is what DRAM leaves after
the statics and the main heap, and `MAIN_BYTES` (`src/heap.rs`) is the balancing item, per kind; the `release esp32` CI job
also builds `test esp32` (the bench image) so that a static growth that only breaks its link is caught.
`--nvs <image>` writes an `nvs` image (`cargo run -p nova-nvs -- provision --out nvs.bin --partition-table partitions/min_spiffs.csv
[--fixture l2 | --installer-max-ma N ...]`, `tools/nova-nvs/README.md`) into the `.merged.bin` at the `nvs` row of the partition table; the
app image is unchanged. `NOVA_SIZE_REPORT=<file>` appends one size line per build (CI uploads it). `test` images also take
`-- --features force-single-core` (the single-core layout on any chip), `-- --features force-hook-gate` (the installer-session gate of
the hook routes on any chip), `-- --features force-ap-no-page` (the access point's HTTP connections never start, an image
with a network and no page, for `tests/l2/test_image_validity.py`) and `-- --features no-handover-note` (the image never reads, clears or writes the hand-over note, to simulate
an older firmware version in `tests/l2/test_ota_handover.py`, built by `ci-run.sh nova build` with
`--version-suffix m`; it implies `test-hooks`, so `build.rs` and `check-guard.sh` refuse it in release and emu images); `NOVA_SNTP_PORT=<port>` (test and emu images only) moves the SNTP port for L2, a release image always uses 123.
`NOVA_VERSION` (crate version + `+` + revision, also in the app descriptor) and `BUILD_UNIX_S`
(`SOURCE_DATE_EPOCH`, else the commit time, never below 2026-01-01) are functions of the commit and of its version
tag, not of the wall clock. The revision is the tag `vX.Y.Z` of the commit, else its hash, with `-dirty` after either
when a tracked file differs (`revision.rs`, tested by `crates/api/tests/version_revision.rs`); `build.sh` exports `SOURCE_DATE_EPOCH` (the bootloader crate's build time follows it) and remaps
the home, checkout, target and toolchain paths, so that no home directory is in the image. Two clean
builds of one commit from the same path are byte-identical; from two paths they most likely are not (cargo's `-C metadata`).

`test` images only: `--version-suffix <s>` (<= 8 chars of `[A-Za-z0-9.-]`) makes `NOVA_VERSION` and the app descriptor version
`<crate>+<describe>.<s>`, and `--fail-boot <seconds>` adds the `fail-boot` feature (a panic that many seconds after start, decimals
allowed such as `0.5`, `src/fail_boot.rs`; the OTA rollback probe, `tests/l2/README.md`). `--fail-boot-early` (with `--fail-boot`)
moves the panic into `storage::boot`, before the self-mark's invalidating write and before any target: the entry stays bootable and the
board keeps restarting. Their images are named `nova-test-<chip>[-fail-boot][-<s>]`; `build.rs` and
`check-guard.sh` refuse all three in release and emu images. The `test-hooks` routes `/debug/ota-reset`, `/debug/ota-hold` and
`/debug/ota-flip` (`src/hooks.rs`) cut an update between two flash calls, hold its switch between the `otadata` erase and write, and
flip a byte before a read-back.

## Publishing a version

The Firmware page of Nova offers three channels:

| Channel | Name | What it holds | Release page |
|---|---|---|---|
| Development | `1a2b3c4` | the last commit of `main` that passed every test, or one published by hand | no |
| Beta | `v1.3.0-beta.2` | the highest of all versions, beta or stable | yes, marked as a prerelease |
| Stable | `v1.2.0` | the highest `vX.Y.Z` | yes |

A commit is published only when one run of the **nightly** workflow passed every test on it, in at most two attempts.
The one exception is a development version published by hand (below). A version goes through the three channels, always on one and the same commit: development, then
beta, then stable.

**Never push a `v*` tag.** It starts nothing, and this repository refuses to move or delete it: its number is lost.
The **release** workflow creates the tag, as its last step.

### 1. Development

The **nightly** workflow runs on `main` every night. To publish at once: **Actions** > **nightly** >
**Run workflow**, branch `main` (more than an hour). When it is green, **site** starts by itself and publishes the
image. `latest.json` on <https://kipk.github.io/openevse-nova/latest.json> then names the commit (up to 10 minutes
later).

Without the tests, to try something on a board at once: **Actions** > **development** > **Run workflow**, branch
`main`. Only for a board that you can reach with a USB cable: nothing but the build was checked. Yet every charger set to
Development is offered it: if the **nightly** run then fails on that commit, delete its **development** run and run
**site**. Such a commit becomes a beta only after a green **nightly** run.

### 2. Beta

Before a version, complete the language files: `node web-ui/scripts/locales.mjs --complete` must pass.

1. On a charger, install the development version from its Firmware page (channel Development) and try it. Note its
   7 characters: they name the commit.
2. **Actions** > **release** > **Run workflow**, branch `main`: version `v1.3.0-beta.1`, commit = those 7 characters.
3. Check that **release**, then **site**, are green. The release page holds `nova-esp32-v1.3.0-beta.1.bin` (update
   file, every board), `nova-esp32-v1.3.0-beta.1-usb-4mb.bin` and `nova-esp32-v1.3.0-beta.1-usb-16mb.bin` (first
   installation by USB, one per size of flash), and can no longer be changed.

### 3. Stable

Once the beta did well on a charger: **release** again, with version `v1.3.0` and the commit of the beta.

### What is refused

The run fails before anything is written, so there is no tag and the same version can be asked for again:

- the version is not `vX.Y.Z` or `vX.Y.Z-beta.N` (N from 1 to 99, no leading zero);
- a stable version without a published beta of its number on the very same commit;
- the commit is not on `main`, has no successful **nightly** run, or its time is later than now;
- the number is not higher than every `v*` tag (that of a withdrawn version counts), or the commit does not hold the
  highest one: once `v1.1.0-beta.1` is out, there is no `v1.0.1` any more;
- `.github/workflows/` of the commit differs from that of `main`: run **nightly** on a newer commit (for a stable
  version, publish a new beta there first);
- the build fails, passes its size limit, or does not print `help: <version>`.

### If something fails

- **publish** job: if a draft of the version is left on the **Releases** page, delete it, then **Re-run failed jobs**.
- **site**: start it by hand, **Actions** > **site** > **Run workflow**, branch `main`.
- GitHub refuses the tag to the workflow (to be seen at the first version): delete the draft, download the artifact
  `release-files` from the run page, then **Releases** > **Draft a new release**: the version as a new tag, the commit
  as target, the three files, **Set as a pre-release** for a beta, **Publish**. Then run **site** by hand.

### Withdraw a version

**A version** (stable or beta): delete its release on the **Releases** page, then run **site** by hand. Its file is
then nowhere, and its channel names the highest of the others. The tag stays, and its number is never used again. A
stable version and its beta are the same code: if the code is at fault, delete both releases.

**A development version**: first correct `main` (revert) and push, else the next night publishes the same fault
again. Then delete every **nightly** and **development** run of that commit (**Actions** > the workflow > the run > **...** > **Delete
workflow run**) and run **site** by hand. Run **nightly** to publish the corrected commit.

A faulty beta is often the development version too: do both.

Chargers that installed a withdrawn version keep it: publish a corrected one with a higher number. If nothing is left
to publish, **site** fails and the site stays as it is: unpublish it under **Settings** > **Pages**.

### An older version on a charger

The page lets a user install a version that may be older than the one running. An older version that cannot read
the essential settings of a newer one is never confirmed: a restart of Nova brings the newer version back. If Nova
then stays on Off or refuses the password, restart it. Do not use the reset by the button for that.

### No custom domain

Never give this repository's Pages, nor a `kipk.github.io` user site, a custom domain. The address would then
redirect, and every charger refuses a redirection.

## Over-the-air update

`POST /api/v1/installer/firmware` takes the raw app image (`dist/nova-<kind>-<chip>.bin`, not the `.merged.bin`) with an
installer session and the step-up PIN, or with neither while the Firmware page is open
(`Nova-Installer-Pin` is then ignored). The token comes from `POST /api/v1/auth/login`; the PIN header is the
base64 of the PIN bytes. A Nova image is accepted; an image that is not Nova's (for example upstream's) is refused
unless the query says `?confirm=foreign-image`. The answer is `202 {"project","version","foreign"}` after the switch, then
the unit restarts by itself:

```sh
T=$(curl -s -H 'Content-Type: application/json' -d "{\"pin\":\"$PIN\"}" http://<unit>/api/v1/auth/login | jq -r .token)
curl -H "Authorization: Bearer $T" -H "Nova-Installer-Pin: $(printf %s "$PIN" | base64)" \
     -H "Content-Type: application/octet-stream" --data-binary @firmware/esp32/dist/nova-release-esp32.bin \
     "http://<unit>/api/v1/installer/firmware"
```

`POST /api/v1/installer/firmware/download` with `{"version":"vX.Y.Z"}`, under the same session and PIN, makes the charger
fetch that published version itself from `https://kipk.github.io/openevse-nova/` (`src/http/download.rs`), with the same
answer at the end. It takes 10,240 B more of heap, and needs the time of day.

A new image confirms itself 30 s after it starts. Until then its `otadata` entry says "not
confirmed": an image that panics, resets or loses power in those 30 s is replaced by the previous image at the next
restart, and the old image reports `last_update_failed`.

### Not while charging and the update hold

- **A charge refuses the upload.** With the link up and a fresh reading showing status `charging` (state 0x03), the route
  answers `409 {"error":{"code":"charge_in_progress"}}` before the body is read and again right after the PIN matched, or at once when the page is open: no
  failed PIN attempt is counted, nothing is written and no `$FS` is sent. A vehicle connected but not charging (state B), a
  paused or sleeping controller, no vehicle (A), an unknown state and a link that is down are all accepted. Wait for the
  charge to end or pause it, then upload.
- **A Nova upload holds the charger paused** from the end of its PIN check (from its admission when the Firmware page is open) until it ends (a Nova image posted with
  `?confirm=foreign-image` takes no hold; its switch needs the no-vehicle final check whatever it carries). The hold is the
  permission gate `firmware_update` (state `closed_gates`, `status` "paused" `paused_by` `gate`): `$FS` is the next control
  frame, a resume is refused `409 gate_closed` listing the gate, and a console `$FE`, `$FD` or `$FR` is refused `409
  command_refused` with reason `firmware_update`. It is released with the update latch on every end before the switch
  (refusal, error, stall, client gone, restored switch); Nova's own `$FE` then comes after the 30 s minimum off time and the
  30 s dwell, and a user pause, an external stop or mode Off stays. If a drop never happens, core 1 stops honouring the hold
  400 s after it first saw it (`control: update hold of upload N outlived its bound of 400 s, the gate reopens`).
- **Heap reserve.** A hold that the snapshot proves (the controller read asleep after Nova's accepted `$FS`, within 3 s) uses
  the held reserve (45,208 B instead of 57,496 B: without the 24 hot read-cache lines); otherwise the full one (a foreign-confirmed upload has no hold to prove: always the full one). The upload logs
  `ota: upload N: hold proven, held heap reserve` or `hold not proven, full heap reserve`.

### Hand-over note

A Nova that finds the controller asleep at its start takes it for a stop by someone else, unless the previous run left a
note saying that the sleep is Nova's own gate pause. The note is three words in RTC
slow memory (`[magic, otadata sequence, check]`, one persistent static with the word of an encrypted MQTT attempt, address checked by `build.sh`), with no flash
write. The sequence is that of the `otadata` entry the bootloader boots next: the running image's own entry (1 on a unit
flashed over USB) or, after a held update's switch, the entry the switch writes. There is no note when `otadata` cannot be
read, when no entry selects the running slot, or after a switch that took no hold.

- **Set** by the control loop only, after every `poll_transmit` and before the frame is written, while all of these hold:
  the link is up; a fresh reading shows the controller asleep with its boot lock released; Nova paused it for a closed
  gate (the resume dwell included); Nova owns the controller button; a reading received after the controller accepted
  Nova's latest `$FS` showed it asleep; no command is queued. A user pause, mode Off, an external stop and a pending resume
  are never noted. So there is no note in the first pause after a power cut or a controller reboot (the boot lock stays
  until the first resume).
- **Cleared** by the control loop as soon as one of these stops holding (before any frame or answer leaves it, and before
  Nova's `$FE`); by the network side before it queues any command (one function does both); at an update's switch, before
  the first `otadata` erase; and at every boot, right after the chip's initialisation, once the words are read. A restart
  writes nothing.
- **Accepted** at boot only after reset cause 3 (software: restart or panic) or 7 (watchdog), with a matching magic and
  check word and the sequence of the entry this boot came from. Any other cause (power-on and the reset button included)
  gives no hand-over.
- **Used** only by a first state reading received with the link up, within 15 s of the start, that shows the controller
  asleep with its boot lock released. That sleep is then Nova's gate pause: `$FE` follows the ordinary resume rules (no
  sooner than 30 s after the start, every gate open for the resume dwell). Any other first reading drops the hint.
  Otherwise the sleeping controller is "paused externally" and the user resumes. So a restart needs a Resume if it comes
  before a taken-over pause is confirmed again, and so does a rollback of a new image.

Log lines:

- `control: hand-over note set (entry N)` and `control: hand-over note clear`: each change by the control loop.
- `network: hand-over note clear`: a command or an update's switch cleared it.
- `boot: hand-over note <valid|none|stale>`: what the boot accepted. `stale` is a well-formed note that is not accepted
  (another entry, for example one left by an older image, or another reset cause).
- `boot: hand-over words <N|none>` (`test` images only, not `emu`): the number in the words found, before the boot judges
  them (`none`: three zeros), so that an image that crashes before `boot: hand-over note` still leaves a trace. Written
  straight to the log UART: it comes before the boot banner and has no time stamp.

After an update's switch every restart, an installer restart included, waits as an unattended restart
(`restart: update switched, waiting up to 60 s for pending writes`); the switch is logged as
`ota: upload N: switching, otadata sequence S`.

### L2 tests of the update

`tests/l2/test_ota_hold.py` (the hold and its release paths), `test_ota_handover.py` (the note), the 409 in
`test_ota_timing.py` and the heap rows in `test_stream_heap.py`; see `tests/l2/README.md` "OTA tests". Hardware checks (L3) are reserved for the owner.

Two test images that differ (for the L2 OTA tests; the suffix changes the app descriptor version, `build` in `/api/v1/info`):

```sh
firmware/esp32/build.sh test esp32s3 --version-suffix a    # A: merged image for esp-emu, runs first
firmware/esp32/build.sh test esp32s3 --version-suffix b    # B: the image uploaded over A
```

Rollback test images, `test` kind only (`build.rs` and `check-guard.sh` refuse them in release and emu images):
`--fail-boot <s>` panics `<s>` seconds after start (`--fail-boot 10 --version-suffix f`); with `--fail-boot-early` the
panic comes before the self-mark's first write, so the entry stays bootable and the unit loops (`--fail-boot 0.5
--fail-boot-early --version-suffix e`). Never put one on a board you cannot reflash over USB. How to run the L2 tests:
`tests/l2/README.md` ("OTA tests").

Flashing a real board (L3, owner only): on `openevse_wifi_v1` the USB-serial bridge shares GPIO1/3 with the controller's
RAPI line, so power the controller off or disconnect it while `espflash flash --monitor` runs.

L2 smoke: `L2_CHIP=<esp32s3|esp32> tests/l2/ci-run.sh nova all` (see `tests/l2/README.md`).

## L3: first boot of the esp32 test image on the 4 MB board (pending, owner only)

Run in part on 2026-12-10: OTA boot under the upstream bootloader on v1.0 and 10 min of RAPI link
with the controller emulated through a USB-serial dongle on GPIO1/3. Steps 4 and 5 (GPIO16 log, `HEAP`/`STACK` figures)
are still to do. The image carries the 2026-12-09 bench fixes: the APP CPU is parked at
the top of `main` (so `start_second_core` and the boot-time format never see a running core), the image header
accepts chip v1.0, and the linker keeps the core-0 stack at 32 KB or more. Board: `openevse_wifi_v1`, 4 MB,
ESP32 v1.0, running another firmware (upstream or the `fw-std` spike) under its own bootloader.

1. Build and check the image (the `test` kind starts the radio without credentials: there is no network, so no
   OTA from this image; the way back is the self-mark rollback of the update that installed it, or USB):
   ```sh
   source ~/.cargo/env && . ~/export-esp.sh
   firmware/esp32/build.sh test esp32        # fails above 1,769,472 B (release: 1,671,168 B); prints the size
   python3 -c "import struct;d=open('firmware/esp32/dist/nova-test-esp32.bin','rb').read(24);print('min chip rev',struct.unpack('<H',d[15:17])[0])"
   ```
   The header must say 100 (a build without the setting says 300 and the 4 MB board's bootloader refuses it).
2. Back up the board's flash first (`esptool read_flash 0 0x400000 backup.bin`), and attach a 3.3 V USB-serial
   adapter to GPIO16 (the Nova log, TX only, 115200 8N1). Nova never prints on UART0/GPIO1.
3. Send `dist/nova-test-esp32.bin` (the app image, not the `.merged.bin`) to the running firmware's `/update`
   (upstream's page, or `curl -X POST --data-binary @firmware/esp32/dist/nova-test-esp32.bin -H 'Content-Type: application/octet-stream' http://<board>/update`,
   as in the bench of 2026-12-09; add `-u user:pass` if its HTTP auth is on). The board reboots into Nova.
4. Expected on the GPIO16 log, in order: `nova-esp32 0.0.0+<hash> built <epoch>`; `nvs: upstream ESP-IDF NVS at 0x9000,
   formatting` (the format is a flash erase with the APP CPU parked; `nvs: blank at 0x9000` on a later boot, or
   `nvs: Nova map (or damage)`); `config: commissioned=false installer_max_ma=0 pin=Unclaimed mode=Normal storage=writable` and five
   `config: <record> Absent` lines; `HEAP core1-started`; with the controller attached, `rapi: <ms> TX $GV ...` and
   `rapi: <ms> RX $OK ...` every second or two, then `charger: event .. Link(Up)`; `HEAP periodic` and
   `STACK main high-water: <n> of <total> bytes` and `STACK core1 high-water: <n> of <total> bytes, turns <count>` (the control-turn counter, rising) every 10 s.
5. Pass: no panic, no reset loop and no `CoreAlreadyRunning` over 10 minutes; the bootloader accepts the image
   (no "Image requires chip rev"); `<total>` of the main stack at least 32,768 (the build gives 86,784 B for the release
   image); main high-water under about 24,000 B (esp-emu esp32s3 measured 17,904 B; the spike's OTA code needed 19,296 B);
   core 1 keeps polling RAPI. Save the `HEAP` and `STACK` lines, the reset reason and the first 60 lines of the log
   with the bench results.
6. This procedure only checks the format at boot. To check a run-time write through `ParkedFlash` with
   core 1 running, save a setting and read it back. See `src/flash.rs` for the `OtherCoreRunning` guard.
7. Way back: with the self-mark, an image that never marks itself is replaced by the previous image at its next
   restart (a panic, a reset or a power cut after its first write of `otadata`), so a bad
   bench image installed by OTA needs no cable. USB is still needed if the image panics before the self-mark, or on a board
   whose previous image is not usable: flash the previous image over USB (the board's USB-serial shares GPIO1/3 with the
   controller, so power the controller off while `espflash` runs).

## Console and panics

esp-println can only be built for one output and esp-backtrace prints only through it, so on esp32
(every image kind) esp-println is `no-op`: a panic prints nothing and `custom_halt` resets. The log goes
out on UART2/GPIO16 (hardware) through the `logger` drain task; the `emu` image uses `console.rs`.
For that reason `build.sh` leaves the file names and line numbers of panics out of the esp32 images
(`-Zlocation-detail=none`).

Debug and Trace records are compiled out of every image (`release_max_level_info` on `log` in `Cargo.toml`), and
`main.rs` sets the level to Info. To see them while you investigate, remove that feature and raise the level in
`main.rs`, on a `test` image: the image grows by about 32 KB. Records of the libraries appear on the serial
log only; the debug console keeps theirs from Warn up.

The ROM and the second-stage bootloader still print on UART0/GPIO1 before the app starts (no `$`; as upstream).
