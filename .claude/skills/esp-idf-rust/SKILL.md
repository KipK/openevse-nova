---
name: esp-idf-rust
description: How openevse-nova builds, flashes, sizes and debugs the ESP32 firmware with Rust std on ESP-IDF (esp-idf-svc/hal/sys) — toolchain pinning, targets, partitions, UART mapping per board, memory/task rules, known Xtensa pitfalls. Use for firmware/esp32 work and build failures.
paths:
  - "**/firmware/**"
  - "**/.cargo/**"
  - "**/sdkconfig*"
  - "**/partitions*.csv"
---
# ESP-IDF + Rust (std) for Nova

> **Runtime not decided yet:** the M0 spike (`openspec/changes/m0-foundations`, design D6) compares no_std esp-hal + Embassy (preferred) with ESP-IDF std (fallback). This skill is rewritten after the decision. Hardware target: classic ESP32 (`openevse_wifi_v1`, 4 MB and 16 MB, char LCD only). esp-emu L2 runs an ESP32-S3 build.
>
> M0 fills the exact commands, versions and paths. Until then, treat commands below as the intended shape, and verify before relying on them.

## Toolchain
- Xtensa targets (ESP32, ESP32-S3) need Espressif's forked rustc/LLVM, installed via `espup`. **Pin the version** (`rust-toolchain.toml` channel `esp` plus a documented espup version) and never upgrade it silently. 2026 had ICE and miscompile bugs (esp-rs/rust#282, #283).
- ESP-IDF version: pinned in `.cargo/config.toml` / `ESP_IDF_VERSION` (target v5.5.x). esp-idf-sys builds ESP-IDF itself, so the first build is slow. Cache `.embuild/` in CI.
- Targets: `xtensa-esp32s3-espidf` (S3 board, primary) and `xtensa-esp32-espidf` (classic boards).

## Boards (see audit §1)
| Board | RAPI UART | Notes |
|---|---|---|
| openevse_s3_lcd | UART1 (TX1/RX1, RX pull-up on v1.2) | 16 MB + 8 MB PSRAM, ILI9488 on FSPI, PN532 I2C SDA8/SCL9 |
| openevse_wifi_tft_v1 | UART0 | ESP32, 16 MB, **no PSRAM** (denky32 lies), ILI9488 18-bit SPI (no DMA), I2C SDA22/SCL21 |
| openevse_wifi_v1 (16 MB or 4 MB) | UART0 | char LCD driven over RAPI, PN532 I2C SDA21/SCL22 |
| EmonEVSE | UART0 (VERIFY) | v1-class board, controller v8.2 `.T2` with PP auto-ampacity |

- In the esp-emu build, RAPI must be on **UART1** (only UART0/1 are bridged). Make the UART choice a board-config value.

## Partitions and OTA (spec §21.7: switching upstream ⇄ Nova)
- Use upstream's `min_spiffs.csv` (4 MB, 2 × 0x1E0000 app slots) and `openevse_16mb.csv` (2 × 0x640000) **byte-identical**, from `partitions/`, as long as they don't limit Nova (a documented repartition is acceptable if ever needed). Never rewrite the bootloader. Read the real table at runtime (0x8000), because migrated units have the 16 MB layout.
- The image must boot under the bootloader already on the device: Arduino core 2 / IDF 4.4 on 4 MB units, IDF 5.x on 16 MB units. With esp-hal, include the app descriptor (`esp_bootloader_esp_idf::esp_app_desc!()`).
- Nova owns `nvs` and the FS partition: use or reformat them as Nova's design needs. Preserving upstream data is not required.
- Nova must accept upstream images over OTA (installer-confirmed "foreign firmware").
- Measure the image after every significant dependency change: `espflash save-image --chip <chip> --merge` plus the app bin size. The budget is 1,966,080 B for the 4 MB slot, with ≥ 25 % headroom targeted.

## Runtime rules
- Few FreeRTOS threads: RAPI, control, network/HTTP, UI/display. Set explicit stack sizes and log high-water marks in debug builds.
- The control loop never blocks on network, MQTT, display or flash. Communicate through bounded channels.
- NVS writes are batched, never written from the control loop.
- Enable the task watchdog and panic-reboot. Fast ESP32 recovery is part of the comms-loss strategy.

## Emulator (L2)
- `esp-emu --chip esp32s3 --firmware nova.bin --elf <elf> --uart1-tcp 127.0.0.1:5556 --control-tcp 127.0.0.1:5557 --net "user,net=10.0.2.0/24,hostfwd=tcp:127.0.0.1:18080-:80"`. Set `ESP_EMU_DISABLE_AUTOUPDATES=1` and pin the version.
- Classic ESP32 is weakly emulated (no UART RX-timeout interrupt). Prefer S3 for L2.
