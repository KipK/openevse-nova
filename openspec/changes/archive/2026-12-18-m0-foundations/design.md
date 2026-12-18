# Design

## Context

Greenfield repository: only `openspec/`, `plans/` and the harness exist. The facts behind every decision are in `.local/docs/audit-m0-existing-firmware.md` (§1 boards, §3 RAPI, §4 emulators, §5 ecosystem).

Hardware available:
- official `openevse_wifi_v1` ESP32 boards, 4 MB and 16 MB (character LCD on the controller, no TFT);
- a bench controller (v9 planned);
- a spare charger with a v8.2 controller.

The production EmonEVSE is never used.

## Goals / Non-Goals

**Goals:**
- A `crates/rapi` codec that satisfies `specs/rapi-protocol` and is proven against real golden frames.
- A runtime decision backed by measurements on the 4 MB board.
- A working L2 chain, automated in CI for a smoke scenario.

**Non-Goals:**
- Link management (queue, timeouts, resync, heartbeat), which is M1.
- Any production firmware structure beyond what the spike needs. Spike code is disposable.

## Decisions

### D1. Workspace layout
```
openevse-nova/
├── Cargo.toml            # workspace: crates/*, host-only members
├── rust-toolchain.toml   # pinned
├── crates/rapi/          # no_std codec (this change)
├── tools/nova-rapi-relay/  # Python 3, stdlib asyncio only
├── tests/golden/         # captured frames (*.rapi text files)
└── spikes/{fw-nostd,fw-std}/  # disposable, outside the workspace members
```
The spikes stay out of the host workspace, so `cargo test --workspace` never needs the Xtensa toolchain.

### D2. Codec has no allocator
`crates/rapi` is `#![no_std]` without `alloc` and uses `heapless` for bounded strings and buffers. Alternative considered: `alloc` + `String`, which is simpler but allows unbounded growth on hostile input, and a no-alloc codec fits both runtimes. The API is split into three parts:
- `encode(Command, seq) -> Result<Frame<40>, EncodeError>`;
- a byte-fed `LineReader` that yields complete lines;
- `decode(line) -> Result<Inbound, DecodeError>`, where `Inbound` is a typed response or async event.

Correlation is a small pure function over the pending sequence id, so M1's link manager owns the state and the codec stays stateless.

### D3. Forbidden commands are unrepresentable
`Command` is an enum of the commands Nova uses (`GetVersion`, `GetState`, `SetCurrentVolatile(u8)`, `Sleep`, `Enable`, `ClearBootLock`, `SetVoltage(u32)`, `Heartbeat…`, `LcdPrint{…}`, …). There is no raw-string variant in the normal API. Installer-only commands (`SetCurrentPersistent`, `SetHardwareMax`) sit behind a cargo feature `installer`, which the firmware enables only in the installer-tool code path. Rejected: a string API with a runtime deny-list, because it is easy to bypass and harder to review.

### D4. Golden frames: derived from source, confirmed by spike logs
Golden frames are plain-text `*.rapi` files, one line each, in the form `<ms> <dir> <escaped bytes>`. They come from two sources:
1. **Source-derived (primary, L1):** frames built from the controller's own formatting code. That is `rapi_proc.cpp` `sprintf` formats, `$AT`/`$AB` emission, checksum and sequence-id logic, taken at the v9.0 HEAD and at the v8.2.x tag `5a2cf42`. Each file cites the source line it reproduces. This is exact for formats and needs no hardware.
2. **Spike logs (confirmation, L3):** the spike firmwares log every raw RAPI line. Running them on the bench controller and the v8.2 spare charger during tasks 5.3–5.4 yields real frames, including timing, boot junk and `$AT` interleaving. Those frames are added under `tests/golden/real/`.

No dedicated passive UART tap is needed. Rejected: using OpenEVSE_Emulator output as reference, because its formats diverge (audit §4.1).

### D5. Relay in Python, stdlib only
Python matches OpenEVSE_Emulator's ecosystem and pytest-based scenario runners. It needs no dependencies. Control is a line-based TCP command port on 127.0.0.1. Rejected: `socat`, which exits when one side drops and cannot inject faults.

### D6. Runtime spike protocol
Both spike firmwares implement the same feature list:
- Wi-Fi STA with reconnect;
- an AP provisioning fallback;
- HTTP GET plus a WebSocket echo;
- an MQTT publish/subscribe to a LAN broker without TLS;
- one TLS client connection (HTTPS GET or MQTTS) to measure heap and size, because TLS and OCPP are post-v1 targets (spec §21.6);
- an mDNS announce;
- a UART1 `$GV`/`$GS` round-trip using `crates/rapi`;
- an OTA by uploading the image to the device (HTTP form / `POST /update`), with a rollback test. Nova never pulls firmware from arbitrary URLs; a pull from GitHub releases may come later.
- a dual-core layout (owner request, 2026-12-08): Wi-Fi, network stack, HTTP, MQTT, TLS and OTA on core 0; the RAPI link (and later the control loop) on core 1, so a TLS handshake or a Wi-Fi reconnect cannot delay heartbeat pulses or current corrections. fw-nostd: a second executor started with `esp_rtos::start_second_core` (esp-rtos 0.4: main task pinned to core 0, `esp-radio` tasks pinned to core 0). fw-std: the RAPI thread pinned to core 1. Cross-core data goes through `embassy-sync` / std channels only.

Measured on the 4 MB board:

| Criterion | Pass bar |
|---|---|
| App image size | ≤ 1.4 MB (≥ 25 % headroom in the 1.875 MB slot) |
| Free heap after start | recorded; ≥ 80 KB |
| Free heap during one TLS session | recorded; ≥ 30 KB left |
| Image size with TLS | recorded; must leave room for OCPP on 16 MB, and ideally on 4 MB |
| Wi-Fi | survives 20 AP reboots and reconnects every time |
| Provisioning | AP fallback reachable after 60 s without STA |
| OTA | update applied; a deliberately failing image rolls back |
| RAPI latency under load | recorded: worst RAPI round-trip and worst gap between RAPI frames during a TLS session and during a Wi-Fi reconnect; must stay well below the 2000 ms reply timeout |
| Dev experience | build time, debugging, esp-emu boot (S3 build) |

Firmware-switching criteria (D8 a–c) are pass bars for both variants; (d) is recorded.

Decision rule: prefer no_std if it meets every pass bar, otherwise ESP-IDF std. Record the measurements and the outcome in spec §21.

Provisional outcome (owner, 2026-12-09): `fw-nostd` for now.
- It met every pass bar on hardware; the measurements are in `m1-firmware-integration` design, "Owner answers".
- The deciding factors are long-term support (esp-hal is Espressif's supported Rust path), a Rust network stack, and M1 already being written on it.
- The costs, accepted: flash writes with two cores running (`ParkedFlash`, D7 of m1) and the watchdog are ours to build and prove.
- No mature native-EMAC Ethernet driver exists yet; esp-hal's is unstable since 1.2. This matters only if Ethernet boards are added.
- Task 6.2 stays open until the decision is final. The local ESP-IDF build cache was deleted; a `fw-std` rebuild downloads ESP-IDF again.

### D7. Emulation targets
The hardware target is `xtensa-esp32`. The L2 chain runs an `xtensa-esp32s3` build of the same spike, because esp-emu's classic-ESP32 model lacks the UART RX-timeout interrupt (audit §4.2). One attempt on the classic-ESP32 model is made and its result documented.

### D8. Firmware switching (spec §21.7)
The spikes use upstream's partition tables unchanged. Spike work and L3 tests answer four questions:
- (a) does each runtime's image boot under the bootloader already on a 4 MB unit (Arduino core 2 / ESP-IDF 4.4)?
- (b) do upstream's `/update` and URL OTA accept the image? Upstream has an opt-in signed-OTA mode for 16 MB builds (`REQUIRE_SIGNED_OTA`), documented as shipped disabled (`docs/signed_ota.md`); if a unit refuses the upload with a signature error, record it and switch that unit by USB.
- (c) can Nova OTA back to an upstream image (uploaded to Nova's `/update`)?
- (d) does rollback work under the existing bootloader?

Nova owns the data partitions and chooses its storage purely on technical merit. Preserving upstream data is not a criterion.

## Failure modes

| Failure | Behaviour in this change |
|---|---|
| Corrupted, truncated or over-long inbound frame | Codec returns an error. Nothing is decoded and nothing panics (property-tested) |
| Stale response (wrong sequence id) | Discarded, pending stays pending |
| `$NK` without sequence id | Pending command completes as rejected |
| Controller reboot `$AB` | Emitted as an event. Handled by M1 |
| Relay side drops | Relay retries forever and logs the gap |
| Comms loss to the controller | Out of scope here. The M1 heartbeat policy (6 A) applies |

## Risks / Trade-offs

- [esp-radio is still 1.0-beta and needs esp-hal `unstable`] → Pin exact versions in the spike. The pass bars include Wi-Fi robustness, and ESP-IDF std stays the fallback.
- [The Xtensa toolchain fork had ICE and miscompile bugs in 2026] → Pin the toolchain, and keep L3 smoke checks on the real board.
- [Source-derived frames could misread the C code, or the deployed v8 build may differ from the git tag] → Spike logs on real controllers confirm them (`$GV` identifies the exact build). Discrepancies are fixed in task 6.1.
- [The spike may tempt reuse of throwaway code] → `spikes/` is deleted, or moved to an archive branch, when the change is archived.
- [OpenEVSE_Emulator lacks `$SB`/`$SV`/`$SY`-ack] → Not needed in M0. The relay's injection covers M0 scenarios.
