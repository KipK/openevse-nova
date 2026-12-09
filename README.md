# OpenEVSE Nova

A from-scratch Rust firmware for the WiFi/network module (ESP32) of
[OpenEVSE](https://www.openevse.com/) EV chargers.

> **Status: early development (milestones M0 and M1). Not usable for charging yet.**
> Nothing here should be flashed on a charger in daily use.
>
> This is an independent community project. It is not affiliated with or endorsed by
> OpenEVSE Inc.; "OpenEVSE" refers to the hardware and controller firmware it talks to.

## What it is

An OpenEVSE charger has two processors:

- the **controller** (ATmega328P or SAMD21, [`open_evse`](https://github.com/OpenEVSE/open_evse)
  firmware) owns electrical safety: pilot signal, relays, GFCI, ground and stuck-relay checks,
  temperature, current limits;
- the **WiFi module** (ESP32) provides the network side: web UI, MQTT, Home Assistant,
  solar divert, scheduling, RFID, LCD messages. It drives the controller over a serial line
  using the RAPI protocol.

Nova replaces only the **WiFi module** firmware (today
[`openevse_esp32_firmware`](https://github.com/OpenEVSE/openevse_esp32_firmware)).
The controller and its firmware are used unchanged, and they keep the last word on safety.

### Goals

- **Safe by construction.** Every current limit (installer, installation, cable/PP,
  load shedding, user, solar, schedule) is combined with `min`; permissions are AND-ed.
  No source can raise the current above another source's cap. External data (meter,
  vehicle) is untrusted and expires. Commands that could disable a controller safety check
  cannot be expressed in normal code.
- **Defined behaviour when things fail.** If the WiFi module crashes or loses the serial
  link, the controller's heartbeat drops the charge to 6 A. Controller reboots, stale
  meter data and lost network are explicit, tested cases.
- **A clean, small API.** A new versioned HTTP/WebSocket API and MQTT topics, with
  Home Assistant integration. The legacy OpenEVSE WiFi API is deliberately **not** reproduced.
- **Testable without hardware.** Protocol and domain logic run as host tests; the firmware
  runs in an ESP32 emulator against a simulated controller in CI.
- **Room to grow.** TLS, OCPP 1.6J and TFT displays are planned after v1; v1 choices must not block them.

### Supported hardware (target)

| Part | Support |
|---|---|
| WiFi module | Official `openevse_wifi_v1` boards, classic ESP32, 4 MB and 16 MB flash |
| Display | 16×2 character LCD driven by the controller (TFT: post-v1) |
| Controller firmware | v8.2 and v9.0 (RAPI 5.2.1 / 6.0.0) |
| Flash layout | Same partition tables as the upstream WiFi firmware, so you can switch firmware over the air in both directions |

## Repository layout

| Path | Content |
|---|---|
| `crates/rapi/` | `no_std`, allocation-free RAPI codec: framing, checksums, sequence ids, typed replies, controller variant detection |
| `tools/nova-rapi-relay/` | Python test relay between the emulated ESP32 UART and the controller simulator, with fault injection and real-controller framing |
| `tests/golden/` | Reference RAPI frames derived from the controller source (v8.2 and v9.0), replayed by the codec tests |
| `tests/l2/` | Emulated end-to-end smoke test: firmware in `esp-emu` ↔ relay ↔ [OpenEVSE_Emulator](https://github.com/jeremypoulter/OpenEVSE_Emulator) |
| `spikes/` | Throwaway firmwares used to choose the runtime (`fw-nostd`: esp-hal + Embassy; `fw-std`: ESP-IDF). Removed once the choice is made |
| `partitions/` | Upstream partition tables, unchanged |
| `openspec/` | Specifications and change proposals ([OpenSpec](https://github.com/Fission-AI/OpenSpec)): the source of truth for what is built |
| `plans/` | Milestone plan (in French) |

## Building and testing

Host side (Rust stable, pinned in `rust-toolchain.toml`):

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Test relay (Python ≥ 3.11, stdlib only; pytest for tests):

```sh
cd tools/nova-rapi-relay
python3 -m venv .venv && .venv/bin/pip install pytest
.venv/bin/pytest -q
```

Firmware spikes need the Xtensa Rust toolchain from [espup](https://github.com/esp-rs/espup);
versions and install commands are in [`spikes/TOOLCHAIN.md`](spikes/TOOLCHAIN.md):

```sh
. ~/export-esp.sh
spikes/fw-nostd/build.sh esp32 tls     # or esp32s3, notls
spikes/fw-std/build.sh esp32 tls
```

Emulated smoke test (needs Docker and [esp-emu](https://github.com/espressif/esp-emulator));
see [`tests/l2/README.md`](tests/l2/README.md):

```sh
tests/l2/ci-run.sh fw-nostd all
```

### Verification levels

Every behaviour claim in this project states how it was checked:

- **L1**: host tests (unit, property and golden-frame tests);
- **L2**: emulated ESP32 against a simulated controller;
- **L3**: real hardware on a bench controller.

## Roadmap to v1

Ticked items are done and verified at least on host tests (L1); details live in
`openspec/changes/` and `plans/`.

**M0: foundations**
- [x] RAPI codec, golden frames from the controller source, test relay
- [x] Emulated chain (firmware in esp-emu ↔ relay ↔ controller simulator) in CI
- [x] Runtime spikes measured on real boards: size, heap, TLS, OTA and rollback, Wi-Fi loss, RAPI latency
- [ ] Bench controller checks and replay of real RAPI frames
- [ ] Final runtime decision (provisionally no_std: esp-hal + Embassy)

**M1: minimal useful firmware**
- [x] Domain logic: RAPI link manager, constraint resolver, charger state, Normal/Off modes, user limit
- [x] Configuration model and HTTP API v1 handlers (host side)
- [x] Firmware control core on its own CPU core
- [ ] Configuration storage in flash, power-cut safe (in safety review)
- [ ] Network: Wi-Fi with access-point fallback, DHCP, mDNS, time sync
- [ ] HTTP/WebSocket server, auth and installer paths, watchdog, OTA
- [ ] Mobile-first web UI (French and English)
- [ ] Emulated scenario suite and hardware checks; upstream → Nova switch over the air

**M2: energy management**
- [ ] Meter input (API and MQTT) with freshness per source
- [ ] Load shedding and solar divert
- [ ] Scheduled mode, boost and session limits

**M3: Home Assistant and MQTT**
- [ ] "Nova HA" integration (HACS)
- [ ] MQTT topics, device discovery, vehicle data and SOC limit

**M4: hardware UX and access**
- [ ] RFID, 16×2 LCD, buttons, RGB LED
- [ ] Installer area and session history

**M5: hardening**
- [ ] Signed OTA with rollback, security review, long-run tests
- [ ] User and installer documentation, migration guide from upstream

After v1: TLS, OCPP 1.6J, TFT displays.

## Contributing

Feature work goes through OpenSpec: a change proposal in `openspec/changes/` (proposal,
design, specs with scenarios, tasks) before code. Changes touching RAPI, charging current,
authorization or energy management get a dedicated safety review.

The upstream OpenEVSE repositories are used as references for behaviour and protocol
facts only; no code is copied from them.

## License

[GPL-3.0](LICENSE).
