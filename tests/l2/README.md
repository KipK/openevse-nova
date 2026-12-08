# L2 smoke: esp-emu UART1 <-> nova-rapi-relay <-> OpenEVSE_Emulator

`test_smoke_chain.py` proves the `$GV`/`$GS` round trip of a firmware image running in `esp-emu`
(L2 evidence only, not hardware). It starts, in order: a simulator container
(`ghcr.io/jeremypoulter/openevse_emulator:latest`, loopback port), `nova-rapi-relay --strict`, and
`esp-emu` with the image. It waits for the firmware's `rapi: <ms> RX $OK ...` log lines and the decoded
`$GV`/`$GS` replies, cross-checks the relay frame log, then stops everything (also on failure).
All ports are free ephemeral ones, so it can run next to other emulator sessions.

## Run

```sh
cd tests/l2
python3 -m venv .venv && .venv/bin/pip install pytest      # once; Python >= 3.11 (relay needs it)
export PATH=$HOME/.local/bin:$PATH                         # esp-emu 1.5.0
.venv/bin/pytest -q                                        # ~7 s with a warm Docker cache
```

Needs `esp-emu` on PATH, Docker, and a merged flash image. Build the default one with
`cd spikes/fw-std && NOVA_WIFI_SSID=myssid NOVA_WIFI_PSK=mypassword NOVA_MQTT_HOST=10.0.2.1 ./build.sh esp32s3 tls`
(esp-emu's soft AP is `myssid`/`mypassword`, the gateway is 10.0.2.1; the smoke itself does not need Wi-Fi).
The test is skipped when the image, `esp-emu` or `docker` is missing.

## Environment

| Variable | Default | Meaning |
|---|---|---|
| `NOVA_L2_IMAGE` | `spikes/fw-std/dist/fw-std-esp32s3-tls.merged.bin` | merged flash image (bootloader + partition table + app). Pass another image (e.g. fw-nostd) to test it |
| `NOVA_L2_CHIP` | `esp32s3` if the file name contains it, else `esp32` | esp-emu `--chip` |
| `NOVA_L2_ELF` | unset | ELF for esp-emu backtraces |
| `NOVA_L2_WAIT` | `90` | seconds to wait for the replies |
| `NOVA_L2_SIM_IMAGE` | `ghcr.io/jeremypoulter/openevse_emulator:latest` | simulator image (pin a tag in CI) |
| `NOVA_L2_ARTIFACTS` | `tests/l2/artifacts/` (gitignored) | `emu.log`, `relay.log`, `heap.txt`, `emu-host.log` |
| `NOVA_L2_GV_DATA`, `NOVA_L2_GS_DATA` | regexes for the `$OK` payloads | the controller reply shapes |
| `NOVA_L2_GV_DECODED`, `NOVA_L2_GS_DECODED` | `rapi: version Ok(` / `rapi: status Ok(` | firmware log lines proving the reply was decoded (fw-std format; override for other images) |

The classic ESP32 image works the same way: `NOVA_L2_IMAGE=.../fw-std-esp32-tls.merged.bin`.

## fw-nostd image

```sh
cd spikes/fw-nostd && . ~/export-esp.sh
NOVA_WIFI_SSID=myssid NOVA_WIFI_PSK=mypassword NOVA_MQTT_HOST=10.0.2.1 \
  cargo build --release --no-default-features --features esp32s3,tls --target xtensa-esp32s3-none-elf
espflash save-image --chip esp32s3 --merge --flash-size 4mb --partition-table ../../partitions/min_spiffs.csv \
  target/xtensa-esp32s3-none-elf/release/fw-nostd dist/fw-nostd-esp32s3-tls.merged.bin
cd ../../tests/l2
NOVA_L2_IMAGE=$PWD/../../spikes/fw-nostd/dist/fw-nostd-esp32s3-tls.merged.bin NOVA_L2_CHIP=esp32s3 \
  NOVA_L2_GV_DECODED='rapi: GV ' NOVA_L2_GS_DECODED='rapi: GS ' .venv/bin/pytest -q
```

## Known simulator divergence

OpenEVSE_Emulator answers `$GG` with 4 fields (`$OK 0 240000 1 0`); the real controller sends 2
(`rapi_proc.cpp:772`, `"%ld %ld"` mA mV). `rapi::typed::meter` correctly rejects the simulator's
form, so the smoke only asserts `$GV` and `$GS`.
