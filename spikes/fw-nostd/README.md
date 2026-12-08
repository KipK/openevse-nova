# fw-nostd (M0 runtime spike, disposable)

esp-hal 1.2 + esp-rtos (Embassy) + esp-radio, with the D6 feature list. See `Cargo.toml` for the
exact pins and `../TOOLCHAIN.md` for the toolchain. Features: `esp32` (default, hardware),
`esp32s3` (L2 emulator), `tls` (default on).

```sh
source ~/.cargo/env && . ~/export-esp.sh
cargo build --release                                                  # classic ESP32
cargo build --release --no-default-features --features esp32s3,tls --target xtensa-esp32s3-none-elf
cargo build --release --no-default-features --features esp32           # without TLS (size check)
espflash save-image --chip esp32 --flash-size 4mb --partition-table ../../partitions/min_spiffs.csv \
    target/xtensa-esp32-none-elf/release/fw-nostd app.bin            # app image, slot = 1,966,080 B
espflash save-image --merge --chip esp32s3 --flash-size 4mb --partition-table ../../partitions/min_spiffs.csv \
    target/xtensa-esp32s3-none-elf/release/fw-nostd nova.bin          # merged image for esp-emu
```

Build-time configuration (env vars, never committed): `NOVA_WIFI_SSID`, `NOVA_WIFI_PSK`,
`NOVA_MQTT_HOST`, `NOVA_TLS_HOST` (+ `NOVA_TLS_PORT`), `NOVA_OTA_URL` (http only),
`NOVA_OTA_AUTOCONFIRM=0`, `NOVA_OTA_FAIL_BOOT=1` (deliberately failing image for rollback tests).

Pins (see `src/board.rs`): classic ESP32 `openevse_wifi_v1` has RAPI on GPIO1/GPIO3 (UART1
peripheral via the GPIO matrix) and the console on GPIO16 (UART2 TX); ESP32-S3 has RAPI on UART1
GPIO17 TX / GPIO18 RX and the console on UART0 GPIO43.

HTTP: `/`, `/status`, `/ws` (echo), `/ota/start`, `/ota/confirm`, `/ota/rollback`.
RAPI log lines look like `RAPI <ms> TX|RX <escaped bytes>`; only `$GV`/`$GS`/`$GG` are ever sent.
