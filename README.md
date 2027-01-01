# OpenEVSE Nova

**Your [OpenEVSE](https://www.openevse.com/) charger, reborn.** Nova is a new firmware for its Wi-Fi board: a fast
web page made for your phone, charging that follows your home, your panels and your off-peak hours, and nothing in the
cloud.

**[Install it](docs/en/switch-to-nova.md) · Guides: [English](docs/en/README.md) | [Français](docs/fr/README.md) · [Home Assistant card](https://github.com/KipK/openevse-nova-card) · [API](api/README.md)**

<p align="center">
  <img src="docs/images/charge-light.png" alt="Charging screen, light theme: a block filled with the battery of the car up to 62 %, power, allowed maximum, session energy, charging time, mode and pause button" width="250">
  &nbsp;
  <img src="docs/images/charge-dark.png" alt="Charging screen, dark theme, in Solar mode: 2.5 kW, following the sun up to 11 A, with Pause and Boost" width="250">
  &nbsp;
  <a href="https://github.com/KipK/openevse-nova-card"><img src="docs/images/home-assistant-card.png" alt="The Home Assistant card: charging from the sun at 2.5 kW, car battery at 64 % with a limit of 80 %, current slider, mode, pause and Boost" width="250"></a>
</p>

- **Local.** No account, no cloud. Your charger talks to your home, and keeps charging without the Internet.
- **Simple.** What matters is on one screen, in English or French. Each option stays out of sight until you turn it on.
- **Careful.** The lowest limit always wins, and old data is never trusted.
- **Reversible.** Install it from your browser without opening the charger, and go back the same way.

> **The first release is in preparation.** Nova is an independent community project, not affiliated with or endorsed by
> OpenEVSE Inc.

## What Nova does

### Charge the way you want

- **[Off-peak hours](docs/en/scheduled-charging.md)**: weekly slots, an energy goal, and a random start so that a whole street does not switch on together
- **[Solar](docs/en/solar-charging.md)**: the car takes what your panels would send to the grid, home battery included
- **[Boost](docs/en/scheduled-charging.md#i-need-the-car-now)**: need the car now? One tap
- **[Limits](docs/en/user-guide.md#stop-this-charge-after-a-time-or-an-energy)**: stop after a time, an energy, at 80 % of battery or at a range
- **[Manual start](docs/en/user-guide.md#start-each-charge-yourself)**: the car waits for your go-ahead
- **[Badges](docs/en/badges.md)**: keep the charger for the people you choose, even without a network

### Look after your home

- **[Load shedding](docs/en/load-shedding.md)**: oven on? The car slows down, then speeds up again, on one or three phases
- **[Any meter](docs/en/home-meter.md)**: values over MQTT or HTTP, and the "limit exceeded" signal of meters that have one
- **[Cable detection](docs/en/charger-settings.md#cable-detection)**: a smaller cable lowers the current by itself
- **[Charger health](docs/en/troubleshooting.md#the-charger-health)**: heat, faults and safety checks, in plain words

### Know what is going on

- A **live screen** that fills up with your car's battery and always says why charging waits or slows down
- **[Your car's battery](docs/en/vehicle.md)**, range and time left, from Home Assistant, TeslaMate or any other source
- **[History](docs/en/user-guide.md#history)** of the last 50 charges, and a total energy counter
- The **[light](docs/en/user-guide.md#the-light-on-the-charger)** and the **[screen](docs/en/user-guide.md#the-chargers-screen)** of the charger, in your language, dark at rest if you like

### Connect it

- **[Home Assistant](docs/en/home-assistant.md)**: the charger appears by itself over MQTT, with a [dashboard card](https://github.com/KipK/openevse-nova-card) of its own
- **[On your phone](docs/en/https-access.md)**: installs like an app when you open it over HTTPS
- **[An open API](api/README.md)**: HTTP, WebSocket and [MQTT](api/mqtt.md), fully documented ([browse it](https://redocly.github.io/redoc/?nocors&url=https://raw.githubusercontent.com/KipK/openevse-nova/main/api/openapi.yaml))

### Live with it

- **Guided first setup** from your phone, over the charger's own Wi-Fi
- **[Safe updates](docs/en/installation.md#update-the-firmware)** from the browser: if a new version does not start, the previous one comes back
- **Power cuts** are planned for: your settings, limits and counters are kept
- **[An installer password](docs/en/installation.md#choose-which-pages-ask-for-the-password)** on the pages you choose, and [your settings in a file](docs/en/installation.md#save-and-restore-the-settings)

## Get Nova

Your charger needs the standard OpenEVSE Wi-Fi board and a controller in version 8.2.3 or later.

**[Switch to Nova](docs/en/switch-to-nova.md)** shows how to check your charger, install Nova and go back.
Only install files from a trusted source: Nova checks that a file is sound, not who published it.

<details>
<summary><b>Supported hardware in detail</b></summary>

| Part | Support |
|---|---|
| WiFi module | Official `openevse_wifi_v1` boards: classic ESP32, 4 MB and 16 MB flash, every chip revision |
| Network | Wi-Fi, with the charger's own access point as a fallback |
| Display | 16×2 character LCD driven by the controller |
| Badge reader (optional) | PN532 on I2C (address 0x24, SDA GPIO21, SCL GPIO22), for 13.56 MHz ISO 14443-A badges such as MIFARE |
| Controller firmware | 8.2.3 or later, v9.x included (RAPI 5.2.1 / 6.0.0) |
| Flash layout | Same partition tables as the original firmware, so you can switch over the air in both directions |

Older controllers must be [updated first](https://github.com/OpenEVSE/open_evse). Up to 8.2.0 the standard builds have
no heartbeat supervision, and Nova does not charge without it. Up to 8.2.1 they also lack the boot lock, which keeps a
controller that has just restarted from charging before Nova is ready.

</details>

## Safety first

An OpenEVSE charger has two processors. The **controller** owns electrical safety: pilot signal, relays, ground fault and
stuck-relay checks, temperature. The **Wi-Fi board** brings the network and the comfort. **Nova replaces only the
firmware of the Wi-Fi board.** The controller keeps its own, unchanged, and has the last word.

- **The lowest limit wins.** Circuit, cable, load shedding, your own choice, solar: no source can raise the current above
  another one's limit.
- **Old data expires.** A meter or a car that goes silent is never taken at its last word.
- **Failure is planned for.** If Nova stops or loses the controller, the controller lowers the charge to 6 A by itself.
- **Charging rules are tested** on a PC, then on an emulated ESP32 facing a simulated controller, and tried with a real
  car on a real charger.

## What comes next

- Encrypted connections (TLS), for the web page and MQTT
- Updates straight from GitHub
- OCPP 1.6J
- TFT displays
- Ethernet
- One day, an open Wi-Fi driver in Rust, for a firmware that is Rust all the way down

---

*From here on, it gets technical.*

## Why bare-metal async Rust

Nova is written from scratch in Rust: **`no_std`, fully async, built on
[esp-hal](https://github.com/esp-rs/esp-hal) and [Embassy](https://embassy.dev)**. No ESP-IDF, no FreeRTOS and no
Arduino layer underneath, just Rust from the first line of `main`.

Most ESP32 firmware, the current OpenEVSE WiFi firmware included, is C/C++ on top of
Espressif's ESP-IDF: FreeRTOS threads, the lwIP network stack and Arduino libraries. Each thread
has its own stack, reserved up front, and threads share data through locks.

Nova takes another route. It is one `no_std` Rust program running directly on the chip:

- **esp-hal** drives the hardware (UART, flash, timers, random number generator);
- **Embassy**, hosted by **esp-rtos** (a small Rust scheduler that the radio driver needs), runs
  every task as `async` Rust;
- **embassy-net** (smoltcp) is the TCP/IP stack, **picoserve** the HTTP server, and **edge-dhcp**
  the access point's DHCP server. All of these are Rust crates from crates.io. Nova answers mDNS
  with its own code (`crates/api/src/mdns.rs`).

### What `no_std` gives

- **One language and one compiler for the whole program.** There is no C SDK to wrap and no FFI
  glue to keep in sync. The borrow checker covers everything, from the RAPI parser to the HTTP
  server and the flash storage. Safe Rust rules out use-after-free and data races at compile time,
  and an out-of-bounds index stops with a checked panic instead of silently corrupting memory.
- **Nothing hidden.** Every task, buffer and stack is declared in the source and sized at build
  time. The RAM budget is part of the design, and the build checks it:
  - the linker refuses a main stack under 32 KB;
  - the build refuses an image over its size gate.
- **Small and reproducible images.** The release image is about 1.4 MB today. That covers Wi-Fi
  with access-point fallback, DHCP, mDNS, SNTP, MQTT, power-cut-safe storage, the HTTP and
  WebSocket API, the web UI, over-the-air updates, load shedding, solar and
  scheduled charging, session limits, access by badge, and the history of the last charges.
  Two builds of the same commit are byte-identical on any machine.
- **The same code on a PC and on the chip.** The domain crates are plain `no_std` libraries:
  - the RAPI codec;
  - the charger state machine;
  - current limits;
  - configuration.

  They are tested on a PC with a virtual clock, then linked unchanged into the firmware.

### What full async gives

An EV charger's network module spends most of its time waiting: for the controller's reply, a
network packet, a timer, a flash write. In async Rust each wait is an `.await`, and each task
compiles into a state machine that needs no stack of its own.

- **Plenty of concurrency for little RAM.** Wi-Fi, DHCP, mDNS, SNTP, the HTTP connections,
  storage and logging all run as tasks on a few executors. A handful of stacks serves them all,
  instead of one reserved stack per thread. On a classic ESP32, where the radio already takes a
  large share of the 520 KB of SRAM, this is what makes the budget fit.
- **Timeouts and cancellation come built in.** Any wait can have a deadline, and dropping a
  future cancels it cleanly. A silent controller or a silent time server is a timeout to handle,
  not a hung thread.
- **Charging control is kept apart from the network.** The control loop and the RAPI link to the
  controller run on their own CPU core, with their own executor, so network load does not hold up
  the link to the controller. First-generation ESP32 chips (before revision 3.0) have a
  silicon erratum that rules this layout out. On those chips the control loop runs as the
  highest-priority thread on core 0.
- **Fewer locks.** Tasks on one executor never preempt each other, so shared state only changes at
  `.await` points. A lock is needed only for state shared across cores or with the radio.

### The challenges

Bare-metal Rust on the ESP32 is young, and Nova meets the hard parts head on:

- **A cooperative scheduler needs discipline.** A task that computes for 200 ms without awaiting
  blocks every other task on its core. Long jobs are therefore cut into steps. For example, PIN
  hashing (PBKDF2) runs 1,000 iterations at a time with a yield in between, so logging in never
  delays the controller link.
- **No ESP-IDF comfort.** Nothing comes for free. Each of these is written and tested here:
  - flash storage that survives power cuts and keeps the upstream partition layout;
  - OTA updates;
  - the console;
  - the watchdog.
- **The classic ESP32 is tight on memory.** The radio driver needs its share of the 520 KB of SRAM.
  Nova takes back the RAM the ROM code used as stack during boot, and treats a free-heap target as a
  release criterion: at least 72 KB free in steady state.
- **A moving ecosystem.** esp-hal 1.x is stable, but the radio crate is still in beta. Nova pins exact
  crates.io versions, never patches upstream crates, and upgrades on purpose.
- **Testing without hardware has limits.** The firmware runs in Espressif's ESP32 emulator in CI
  against a simulated controller. The emulator has gaps of its own, especially on the classic chip, so
  some checks can only be made on real boards.

### What is not Rust (yet)

Nova's own code is 100 % Rust, but a few parts of what runs on the chip are not:

- **The Wi-Fi stack is still Espressif's.** `esp-radio` wraps Espressif's precompiled Wi-Fi and PHY
  libraries, which are closed binary blobs. Everything above them is Rust, including the TCP/IP
  stack. The 802.11 MAC, the radio calibration and the WPA handshake are Espressif's.
- **The second-stage bootloader** is Espressif's prebuilt one, as with the upstream firmware. This is
  what lets you switch firmware over the air in both directions.
- **Ethernet is not supported.** For now Nova has no wired network driver and connects over Wi-Fi only.

The long-term aim is a firmware that is Rust all the way down. Community projects are
reverse-engineering the ESP32's Wi-Fi hardware (for example `esp32-open-mac`). Once an open Rust
driver is mature enough, Nova can drop the blobs. That is a direction, not a dated commitment.

## Repository layout

| Path | Content |
|---|---|
| `firmware/esp32/` | The firmware: esp-hal + esp-rtos (Embassy) + esp-radio, `no_std`. Has its own Cargo workspace and [README](firmware/esp32/README.md) |
| `crates/rapi/` | `no_std`, allocation-free RAPI codec: framing, checksums, sequence ids, typed replies, controller variant detection, link manager |
| `crates/evse-core/` | Charger state, modes, constraint resolver (every current cap combined with `min`), energy meter, grid measurements, load shedding, solar charging |
| `crates/config/` | Configuration records, Wi-Fi policy, wall clock and SNTP client, as sans-IO logic |
| `crates/nvs-map/` | Power-cut-safe record map in the `nvs` partition, shared by the firmware and `tools/nova-nvs` |
| `crates/api/` | HTTP API v1 handlers, installer authentication, sessions, over-the-air update steps, web UI asset table |
| `crates/badge-reader/` | `no_std`, allocation-free badge reader interface, PN532 I2C driver and held-badge filter |
| `api/` | [HTTP and WebSocket reference](api/README.md), [OpenAPI contract](api/openapi.yaml), checks and [MQTT topics](api/mqtt.md) |
| `web-ui/` | The web UI (Svelte 5, French and English), embedded in the firmware. Has its own [README](web-ui/README.md) |
| `ui/` | Early web UI mockups |
| `docs/` | User documentation in [English](docs/en/README.md) (`docs/en/`) and [French](docs/fr/README.md) (`docs/fr/`), its pictures (`docs/images/`), and `docs/help/`, the short texts behind the "?" of the web UI |
| `tools/nova-rapi-relay/` | Python test relay between the emulated ESP32 UART and the controller simulator, with fault injection and real-controller framing |
| `tools/check.sh` | Runs locally the CI jobs that the changed files concern |
| `tools/nova-nvs/` | Host tool that builds and inspects `nvs` images (provisioning, test fixtures) |
| `tests/golden/` | Reference RAPI frames derived from the controller source (v8.2 and v9.0), replayed by the codec tests |
| `tests/l2/` | Emulated end-to-end suite: firmware in `esp-emu` ↔ relay ↔ [OpenEVSE_Emulator](https://github.com/jeremypoulter/OpenEVSE_Emulator) |
| `spikes/` | The original runtime prototypes (`fw-nostd`: esp-hal + Embassy; `fw-std`: ESP-IDF), frozen for reference, and the Xtensa toolchain pins |
| `partitions/` | Upstream partition tables, unchanged |
| `openspec/` | Specifications and change proposals ([OpenSpec](https://github.com/Fission-AI/OpenSpec)): the source of truth for what is built |

## Building and testing

Host side (Rust stable, pinned in `rust-toolchain.toml`):

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The firmware needs the Xtensa Rust toolchain from [espup](https://github.com/esp-rs/espup). Versions
and install commands are in [`spikes/TOOLCHAIN.md`](spikes/TOOLCHAIN.md). Image kinds and size gates
are described in [`firmware/esp32/README.md`](firmware/esp32/README.md).

```sh
source ~/.cargo/env && . ~/export-esp.sh
firmware/esp32/build.sh release esp32     # kinds: release | test | emu; chips: esp32 | esp32s3
```

Test relay (Python ≥ 3.11, stdlib only; pytest for its tests):

```sh
cd tools/nova-rapi-relay
python3 -m venv .venv && .venv/bin/pip install pytest
.venv/bin/pytest -q
```

Emulated suite (needs Docker and [esp-emu](https://github.com/espressif/esp-emulator)); see
[`tests/l2/README.md`](tests/l2/README.md):

```sh
tests/l2/ci-run.sh nova all       # esp32s3 `test` image by default; L2_CHIP=esp32 for the classic chip
```

### Verification levels

Every behaviour claim in this project states how it was checked:

- **L1**: host tests (unit, property and golden-frame tests);
- **L2**: emulated ESP32 against a simulated controller;
- **L3**: real hardware on a bench controller.

## Contributing

Feature work goes through OpenSpec: a change proposal in `openspec/changes/` (proposal, design, specs
with scenarios, tasks) comes before any code. Changes touching RAPI, charging current, authorization or
energy management get a dedicated safety review.

The upstream OpenEVSE repositories are used as references for behaviour and protocol facts only; no
code is copied from them.

## License

[GPL-3.0](LICENSE).
