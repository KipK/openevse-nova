# Spike toolchain (pinned)

| Component | Version |
|---|---|
| espup | 0.19.0 |
| Xtensa Rust (`esp` channel) | 1.100.0.0 (`rustc 1.100.0-nightly (860c29730 2026-11-16)`; was 1.97.0.0 until task 1.9 of `m1-firmware-integration`) |
| xtensa-esp-elf GCC | esp-16.1.0_20260609 |
| Xtensa LLVM (esp-clang) | esp-22.1.4_20260825 (installed by espup with 1.100.0.0) |
| espflash | 4.7.0 |
| ldproxy | latest at install (2026-12-08) |

Install (reproducible):

```sh
cargo install espup@0.19.0 espflash@4.7.0 ldproxy --locked
espup install --targets esp32,esp32s3 --toolchain-version 1.100.0.0 \
  --crosstool-toolchain-version 16.1.0_20260609 --export-file ~/export-esp.sh
. ~/export-esp.sh   # every new shell, before building a spike
```

`rustup` channel `esp` is the name espup gives the Xtensa toolchain; `spikes/rust-toolchain.toml`
selects it for everything under `spikes/`. The host workspace (`crates/`) keeps the stable
toolchain from the root `rust-toolchain.toml` and never needs Xtensa.

Known risk (design): the Xtensa fork had ICE/miscompile bugs in 2026 — do not bump the version
without re-running the spikes and L3 smoke checks.

## fw-std (ESP-IDF std spike)

| Component | Version |
|---|---|
| ESP-IDF | v5.5.6 (`ESP_IDF_VERSION` in `fw-std/.cargo/config.toml`) |
| esp-idf-svc / esp-idf-hal / esp-idf-sys | =0.54.2 / 0.48.0 / 0.39.0 (exact in `Cargo.lock`) |
| embuild (build dep) | =0.33.7 |
| ESP-IDF xtensa-esp-elf GCC (installed by embuild, used for the IDF C build) | esp-14.2.0_20260121 |
| cmake / ninja (installed by embuild, none needed on PATH) | 3.30.2 / 1.12.1 |
| espressif/mdns managed component | 1.15.1 (pinned in `fw-std/Cargo.toml`) |

Extra tools: none beyond the table at the top (`ldproxy`, `espflash`). ESP-IDF tools and the IDF clone
live in `spikes/fw-std/.embuild/` (`ESP_IDF_TOOLS_INSTALL_DIR=workspace`, about 4.5 GB, gitignored).
The first build clones IDF with submodules and installs its Python env and tools (~4 min on top of
the compile); later builds are incremental. Needs network for the IDF clone and the component registry.
`idf_tools.py` refuses to run inside a Python venv, so `fw-std/build.sh` strips venv dirs from `PATH`.

Build: `cd spikes/fw-std && . ~/export-esp.sh && ./build.sh <esp32|esp32s3> <tls|notls>`
(output `dist/fw-std-<chip>-<tls|notls>.bin`, per-variant `target/<chip>-<tls|notls>/`).
Credentials are build-time env only: `NOVA_WIFI_SSID`, `NOVA_WIFI_PSK`, `NOVA_MQTT_HOST`, `NOVA_TLS_URL`.

## Verified: esp-hal builds for both chips (task 1.2)

Checked 2026-12-08 with the toolchain above. `esp-generate 2.0.0` (`cargo install esp-generate --locked`)
templates build as-is, and so does `fw-nostd` (esp-hal 1.2.3 + esp-rtos 0.4.0 + esp-radio 1.0.0-beta.1):

```sh
source ~/.cargo/env && . ~/export-esp.sh
cd spikes/fw-nostd
cargo build --release                                        # xtensa-esp32-none-elf   (default feature `esp32`)
cargo build --release --no-default-features --features esp32s3,tls \
            --target xtensa-esp32s3-none-elf                 # xtensa-esp32s3-none-elf (L2 emulator)
```

The firmware (`firmware/esp32`) moved to esp-hal 1.3.0, esp-rtos 0.5.0, esp-radio 1.0.0-rc.0,
esp-alloc 0.12.0, esp-storage 0.11.0 and esp-bootloader-esp-idf 0.7.0 (task 1.9 of
`m1-firmware-integration`), which declare `rust-version = 1.100`: hence the 1.100.0.0 toolchain
above. The frozen spikes keep the 1.2.x / 0.4.x / 0.6.x set pinned in `fw-nostd/Cargo.toml`;
`fw-nostd` still builds with 1.100.0.0 (checked at task 1.9), `fw-std` was not rebuilt then (the
manual `l2.yml` dispatch re-runs both).
`firmware/esp32/build.sh` passes the unstable compiler option `-Zlocation-detail=none` for esp32: on a toolchain
upgrade, check that it still exists and that the image size has not jumped.
`mbedtls-rs` uses prebuilt MbedTLS libs for `xtensa-esp32-none-elf` and `xtensa-esp32s3-none-elf`,
so no `cmake`/`clang`/`ninja` are needed unless its feature set is changed away from the default `tls`.
