# Proposal

## Why

Before writing charging features, Nova must remove the M0 risks:
- whether the firmware fits a 4 MB ESP32 board;
- which runtime to use (no_std esp-hal + Embassy vs ESP-IDF std);
- whether the emulated integration chain works;
- whether Nova can talk RAPI correctly to both controller generations in the field (v8.2 `.T2` EmonEVSE, v9.0).

The RAPI codec is the foundation every later capability depends on, and it is fully specified by the M0 audit.

## What Changes

- Create the `openevse-nova` Cargo workspace with a host-testable `no_std` RAPI codec crate.
- Add a test relay that connects the emulated ESP32 UART to OpenEVSE_Emulator. It injects transport faults and emulates the real controller's framing.
- Run a **runtime spike**: build the same minimal firmware (Wi-Fi STA + provisioning AP, HTTP + WebSocket, MQTT, one TLS client connection, mDNS, UART RAPI round-trip, OTA) twice, with esp-hal + Embassy and with ESP-IDF std. Compare them on the 4 MB board and record the decision in the architecture spec.
- Prove the emulation chain: esp-emu ↔ relay ↔ OpenEVSE_Emulator, with a `$GV`/`$GS` round-trip.
- Derive golden RAPI test frames from the controller source (v9.0 and v8.2), then confirm them with raw RAPI logs from the spike firmwares running on real controllers.
- Pin the toolchain and add CI for host tests and both firmware targets (ESP32 hardware target, ESP32-S3 emulator target).

## Capabilities

### New Capabilities
- `rapi-protocol`: encoding, decoding and correlation of RAPI frames between Nova and the OpenEVSE controller. It covers framing, checksums, sequence ids, async notifications, typed responses for the commands Nova uses, controller variant detection, and refusing forbidden commands.
- `rapi-test-relay`: the development and CI tool that bridges the emulated ESP32 UART and the simulated controller. It covers reconnection, frame logging, fault injection, and real-controller framing emulation.

### Modified Capabilities
None. No specs exist yet.

## Out of scope

- The RAPI link manager: in-flight queue, timeouts, `$AB` re-sync, heartbeat configuration. That is M1, which builds on this codec.
- Charging modes, constraint resolver, energy management, web UI, HA, MQTT topics, RFID, LCD rendering.
- TFT displays (no test hardware) and Ethernet.
- Any modification of the controller firmware or of the reference repositories.
- Production OTA, security hardening, partition-table freeze. The spike only measures them.

## Safety impact

The codec is the only path by which Nova will emit controller commands.

- Normal code cannot encode the forbidden commands: `$SC n M`, persistent `$SC n`, `$FF <safety> 0` (including `$FF P 0` PP cap and `$FF L 0` boot lock), `$Z0`, `$FF E`, `$SK` without argument, `$FC`.
- The heartbeat fallback is fixed at 6 A; the interval is bounded to 1–60 s.
- A frame the AVR controller would silently drop (over 31 chars) is rejected at encode time.
- No current is commanded to real hardware in this change. Spike firmwares only send read commands (`$GV`, `$GS`, `$GG`) to the bench controller.

## Impact

- New: `Cargo.toml` workspace, `crates/rapi/`, `tools/nova-rapi-relay/`, `spikes/` (throwaway firmwares, removed after the decision), `tests/golden/`, CI workflow, `rust-toolchain.toml`.
- Updates `.local/docs/openevse-rust-architecture-spec.md` §21 (runtime decision, image size results). The agent harness (`esp-firmware-dev`, `esp-idf-rust` skill) is renamed or adjusted if no_std wins.
- Dependencies: none in the codec beyond `core`/`heapless`. The spikes pull either esp-hal / esp-radio / embassy or esp-idf-svc.
