# fw-nostd (M0 runtime spike, disposable)

esp-hal 1.2 + esp-rtos (Embassy) + esp-radio, with the D6 feature list. See `Cargo.toml` for the
exact pins and `../TOOLCHAIN.md` for the toolchain. Features: `esp32` (default, hardware),
`esp32s3` (L2 emulator), `tls` (default on).

```sh
source ~/.cargo/env && . ~/export-esp.sh
cargo build --release                                                  # classic ESP32
cargo build --release --no-default-features --features esp32s3,tls --target xtensa-esp32s3-none-elf
cargo build --release --no-default-features --features esp32           # without TLS (size check)
./build.sh esp32s3 tls    # release build + dist/fw-nostd-esp32s3-tls.bin (app, slot = 1,966,080 B) and .merged.bin (esp-emu)
```

Build-time configuration (env vars, never committed): `NOVA_WIFI_SSID`, `NOVA_WIFI_PSK`,
`NOVA_MQTT_HOST` (+ optional `NOVA_MQTT_USER`, `NOVA_MQTT_PASS`), `NOVA_TLS_HOST` (+ `NOVA_TLS_PORT`),
`NOVA_OTA_AUTOCONFIRM=0`, `NOVA_OTA_FAIL_BOOT=1` (deliberately failing image for rollback tests).

Pins (see `src/board.rs`): classic ESP32 `openevse_wifi_v1` has RAPI on GPIO1/GPIO3 (UART1
peripheral via the GPIO matrix) and the console on GPIO16 (UART2 TX); ESP32-S3 has RAPI on UART1
GPIO17 TX / GPIO18 RX and the console on UART0 GPIO43.

HTTP: `/` (status links + firmware upload form), `/status`, `/ws` (echo), `POST /update`, `/ota/confirm`, `/ota/rollback`.

OTA is by upload, never by URL pull. Contract: `POST /update` with the raw `.bin` app image as body
(`Content-Type: application/octet-stream`, `Content-Length` required; no multipart), e.g.
`curl --data-binary @dist/fw-nostd-esp32s3-tls.bin -H 'Content-Type: application/octet-stream' http://<ip>/update`.
The body is streamed sector by sector into the inactive slot (one 4 KB static buffer). The header is checked
before anything is erased: ESP magic 0xE9, 1..16 segments, chip id of this build (so non-Nova app images of
the same chip, e.g. upstream, are accepted; project/version from the app descriptor are logged when present).
Replies: 200 `rebooting` (reset after ~1 s), 400 bad/other-chip/truncated image, 409 another upload running,
411 no Content-Length, 413 larger than the slot. On any error the slot is not activated. No auth (bench only;
production OTA needs installer auth, M1). The new image is auto-confirmed after 30 s (`/ota/confirm` by hand
with `NOVA_OTA_AUTOCONFIRM=0`); `/ota/rollback` marks it invalid and resets. Automatic rollback of a crashing
image needs a bootloader built with rollback support: the bootloader bundled by espflash (used for the L2
merged image) has none, so `NOVA_OTA_FAIL_BOOT=1` boot-loops there (L3 question, task 5.5).
RAPI log lines look like `rapi: <ms> TX|RX <escaped bytes>` (identical to fw-std); only `$GV`/`$GS`/`$GG` are ever sent.

Diagnostics without the console (the board console is on GPIO16): `GET /status` = `key=value` lines, `GET /log?since=<n>` = 16 KB RAM ring of every `log::*` line as `<seq> <line>` (oldest first; `<seq> # gap: lines a..b lost` when evicted; headers `X-Log-Last`, `X-Uptime-Ms`). Same contract as fw-std. Helpers: `../tools/pull-log.sh <ip> <out>`, `../tools/status.sh <ip>`; golden conversion: `../../tests/golden/log2rapi.py`.
