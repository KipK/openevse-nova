# firmware/esp32

Nova firmware for the classic ESP32 (`openevse_wifi_v1`, default) and the ESP32-S3 (L2 emulation):
`no_std` esp-hal + esp-rtos (Embassy) + esp-radio. Promoted from the M0 spike `spikes/fw-nostd`
(change `m1-firmware-integration`, design D1); the spike stays frozen for reference. Toolchain pins:
`spikes/TOOLCHAIN.md`. Own Cargo workspace, excluded from the host workspace.

Status (task group 1): a skeleton that boots, logs, starts both cores, runs the RAPI UART on core 1
(read-only `$GV`/`$GS`/`$GG` poll, to be replaced by the `Charger` in group 3) and brings up the Wi-Fi
station. Before core 1 starts it reads the partition table, classifies `nvs` (formats only blank or upstream
ESP-IDF data), loads the records through the `nvs-map` crate on `ParkedFlash` (design D7, task 2.3) and logs the
configuration state; the `config` task that writes comes with task 2.4. No MQTT, TLS, OTA, status page or
build-time credentials. Only the esp32s3 `test` image joins esp-emu's
public fixture access point (`myssid`/`mypassword`, until the `nvs` fixture of task 2.5 replaces it); every other
image, bench esp32 `test` images included, starts the radio without credentials.

## Build

```sh
source ~/.cargo/env && . ~/export-esp.sh
firmware/esp32/build.sh <release|test|emu> <esp32|esp32s3> [--nvs <image>]
firmware/esp32/check-guard.sh        # the guard and size-gate refusals, each build must fail
NOVA_LINT=1 firmware/esp32/build.sh <kind> <chip>   # clippy -D warnings for that kind (CI also runs cargo fmt --check)
```

| Kind | Features | Use |
|---|---|---|
| `release` | none | the image that ships (hardware) |
| `test` | `test-hooks` | esp32s3 for L2, esp32 for bench hardware |
| `emu` | `test-hooks`, `emu-poll-rx`, `emu-console-uart0` | esp32, esp-emu only, **never flashed**: its console is UART0 = the controller's RAPI line on `openevse_wifi_v1`; every `$` is printed as `~` |

`build.sh` sets `NOVA_IMAGE`; `build.rs` refuses every other combination (design D13). Output:
`dist/nova-<kind>-<chip>.bin` (app image) and `.merged.bin` (bootloader + partition table + optional
`nvs` image + app, for esp-emu). The build fails above 1,474,560 B (`NOVA_SIZE_GATE` lowers it).
`NOVA_VERSION` (crate version + git describe, also in the app descriptor) and `BUILD_UNIX_S`
(`SOURCE_DATE_EPOCH`, else the commit time, never below 2026-01-01) are functions of the commit, not of the
wall clock; `build.sh` exports `SOURCE_DATE_EPOCH` (the bootloader crate's build time follows it) and remaps
the home, checkout, target and toolchain paths, so a clean build of one commit is byte-identical anywhere.

Flashing a real board (L3, owner only): on `openevse_wifi_v1` the USB-serial bridge shares GPIO1/3 with the controller's
RAPI line, so power the controller off or disconnect it while `espflash flash --monitor` runs.

L2 smoke: `L2_CHIP=<esp32s3|esp32> tests/l2/ci-run.sh nova all` (see `tests/l2/README.md`).

## Console and panics

esp-println can only be built for one output and esp-backtrace prints only through it, so on esp32
(every image kind) esp-println is `no-op`: a panic prints nothing and `custom_halt` resets. The log goes
out on UART2/GPIO16 (hardware) through the `logger` drain task; the `emu` image uses `console.rs`.
The ROM and the second-stage bootloader still print on UART0/GPIO1 before the app starts (no `$`; as upstream).
