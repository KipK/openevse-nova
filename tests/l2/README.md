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
| `NOVA_L2_SIM_IMAGE` | `ghcr.io/jeremypoulter/openevse_emulator:latest` | simulator image; CI pins it by digest (`...@sha256:...`) |
| `NOVA_L2_STRICT` | unset | `1`: a missing image, `esp-emu` or `docker` fails the test instead of skipping it (CI) |
| `NOVA_L2_ARTIFACTS` | `tests/l2/artifacts/` (gitignored) | `emu.log`, `relay.log`, `heap.txt`, `emu-host.log` |
| `NOVA_L2_GV_DATA`, `NOVA_L2_GS_DATA` | regexes for the `$OK` payloads | the controller reply shapes |
| `NOVA_L2_GV_DECODED`, `NOVA_L2_GS_DECODED` | `rapi: version Ok(` / `rapi: status Ok(` | firmware log lines proving the reply was decoded (fw-std format; override for other images). The raw `rapi: <ms> TX\|RX <escaped>` line is the same in both spikes |

The classic ESP32 image works the same way: `NOVA_L2_IMAGE=.../fw-std-esp32-tls.merged.bin`.

## fw-nostd image

```sh
cd spikes/fw-nostd && . ~/export-esp.sh
NOVA_WIFI_SSID=myssid NOVA_WIFI_PSK=mypassword NOVA_MQTT_HOST=10.0.2.1 ./build.sh esp32s3 tls
cd ../../tests/l2
NOVA_L2_IMAGE=$PWD/../../spikes/fw-nostd/dist/fw-nostd-esp32s3-tls.merged.bin NOVA_L2_CHIP=esp32s3 \
  NOVA_L2_GV_DECODED='rapi: GV ' NOVA_L2_GS_DECODED='rapi: GS ' .venv/bin/pytest -q
```

## CI

`.github/workflows/l2.yml` runs this smoke for both spikes (fw-std and fw-nostd, ESP32-S3, TLS) on pushes
to `main` that touch firmware or L2 code, and on manual dispatch. It pins esp-emu, the simulator image
(by digest), espup/Xtensa/espflash, uploads `artifacts/` (`emu.log`, `relay.log`, `heap.txt`) on success
and failure, and sets `NOVA_L2_STRICT=1`. `tests/l2/ci-run.sh <fw-nostd|fw-std> <build|pull|smoke|all>` is what the
workflow runs; use it locally to reproduce a CI result (the simulator digest lives there).

## Known simulator divergence

OpenEVSE_Emulator answers `$GG` with 4 fields (`$OK 0 240000 1 0`); the real controller sends 2
(`rapi_proc.cpp:772`, `"%ld %ld"` mA mV). Nova's typed parsers ignore extra trailing
fields (spec `rapi-protocol`, scenario "Extra trailing fields are ignored"), so the simulator
form decodes too.

## Host link run (`link_host.sh`)

`[NOVA_L2_AUGMENT=0|1] tests/l2/link_host.sh [repo root] [out dir]` runs the `rapi::link` state machine
on the host (`crates/rapi/examples/link_host.rs`) through `nova-rapi-relay --strict` to the pinned
simulator image: resync, target change, injected `$AB`, cut and recovery, with a check of every
emitted frame. Needs Docker and the relay venv. This verifies link logic at L2, not the ESP image.

The simulator has no `$GY`/`$SY`/`$SV`/`$SB`/`$FF`. `NOVA_L2_AUGMENT=1` (default) starts the relay with
`--augment`, which emulates them (and the boot-lock vflag in `$GS`/`$AT`, see the relay README), and the
example asserts the augmented behaviour: heartbeat available, `SY 30 6` only when `$GY` differs,
pulses every interval/3, `$SB` last in the resync, `$SV` accepted, never `SY 165`; the `$AB` is injected
with the relay's `reboot` command. `NOVA_L2_AUGMENT=0` keeps the bare simulator: the link must fail
closed (no pulse, no `$SB`). Augmented behaviour is a model of the controller (L2, relay code), not
the controller itself: real heartbeat and boot-lock behaviour stays L3.
