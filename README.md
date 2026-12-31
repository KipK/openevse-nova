# OpenEVSE Nova

**User documentation: [English](docs/en/README.md) | [Français](docs/fr/README.md)**

**[HTTP and WebSocket API](api/README.md)** · [Browse in Redoc](https://redocly.github.io/redoc/?nocors&url=https://raw.githubusercontent.com/KipK/openevse-nova/main/api/openapi.yaml) · [MQTT](api/mqtt.md)

A from-scratch Rust firmware for the WiFi/network module (ESP32) of
[OpenEVSE](https://www.openevse.com/) EV chargers: **`no_std`, fully async, built on
[esp-hal](https://github.com/esp-rs/esp-hal) and [Embassy](https://embassy.dev)**. It has no
ESP-IDF, no FreeRTOS and no Arduino layer underneath, just Rust from the first line of `main`.

> **Status: first release in preparation.** Nova charges a real car on its author's charger, with load shedding,
> limits and schedule. Not yet tried on real hardware: solar panels, a front button, an iPhone or a Mac.
>
> This is an independent community project. It is not affiliated with or endorsed by
> OpenEVSE Inc.; "OpenEVSE" refers to the hardware and controller firmware it talks to.

## What it is

An OpenEVSE charger has two processors:

- the **controller** (ATmega328P or SAMD21, running the [`open_evse`](https://github.com/OpenEVSE/open_evse)
  firmware) owns electrical safety: pilot signal, relays, GFCI, ground and stuck-relay checks,
  temperature, current limits;
- the **WiFi module** (ESP32) provides the network side: web UI, MQTT, Home Assistant,
  solar divert, scheduling, RFID, LCD messages. It drives the controller over a serial line
  using the RAPI protocol.

Nova replaces only the **WiFi module** firmware (today that is
[`openevse_esp32_firmware`](https://github.com/OpenEVSE/openevse_esp32_firmware)).
The controller and its firmware are used unchanged, and they keep the last word on safety.

## Web UI

Simple web UI, served by the module itself

<p align="center">
  <img src="docs/images/charge-light.png" alt="Charging screen, light theme: a block filled with the battery of the car up to 62 %, power, allowed maximum, session energy, charging time, mode and pause button" width="300">
  &nbsp;
  <img src="docs/images/charge-dark.png" alt="Charging screen, dark theme" width="300">
</p>

## Home Assistant card

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) shows and controls the charger on a
Home Assistant dashboard. Install it from the Marketplace (HACS) and choose the charger: the card finds
the rest, through MQTT discovery.

<p align="center">
  <a href="https://github.com/KipK/openevse-nova-card"><img src="docs/images/home-assistant-card.png" alt="The Home Assistant card: charging from the sun at 2.5 kW, car battery at 64 % with a limit of 80 %, current slider, mode, pause and Boost" width="300"></a>
</p>


## Why bare-metal async Rust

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

## Goals

- **Safe by construction.** Every current limit is combined with `min`, and every permission is AND-ed.
  The limits come from:
  - the installer and the installation;
  - the cable (PP);
  - load shedding;
  - the user;
  - solar.

  The schedule and a session limit only open or close the charge: they set no current.

  No source can raise the current above another source's cap. External data (meter, vehicle) is
  untrusted and expires. Commands that could disable a controller safety check cannot be expressed in
  normal code.
- **Defined behaviour when things fail.** If the WiFi module crashes or loses the serial link, the
  controller's heartbeat drops the charge to 6 A. Controller reboots, stale meter data and network loss
  are explicit cases, each with tests.
- **A clean, small API.** A new versioned HTTP/WebSocket API and MQTT topics, with Home Assistant
  integration. The legacy OpenEVSE WiFi API is deliberately **not** reproduced.
- **Testable without hardware.** Protocol and domain logic run as host tests. The firmware runs in an
  ESP32 emulator against a simulated controller in CI.
- **Room to grow.** TLS, OCPP 1.6J and TFT displays are planned after v1, and choices made for v1 must
  not block them.

### Supported hardware (target)

| Part | Support |
|---|---|
| WiFi module | Official `openevse_wifi_v1` boards: classic ESP32, 4 MB and 16 MB flash, every chip revision (v1.x included) |
| Network | Wi-Fi (station, with access-point fallback). No Ethernet |
| Display | 16×2 character LCD driven by the controller (TFT: post-v1) |
| Badge reader (optional) | PN532 on I2C (address 0x24, SDA GPIO21, SCL GPIO22), for 13.56 MHz ISO 14443-A badges such as MIFARE. No other reader model ([guide](docs/en/badges.md)) |
| Controller firmware | **8.2.3 or later**: v8.2.3 and v9.x (RAPI 5.2.1 / 6.0.0) |
| Flash layout | Same partition tables as the upstream WiFi firmware, so you can switch firmware over the air in both directions |

**Update the controller first if its firmware is older than 8.2.3.** Nova is not tested with older versions.
The standard builds up to 8.2.0 have no heartbeat supervision, and Nova does not charge without it.
Versions up to 8.2.1 also lack the boot lock, which keeps a controller that has just restarted from charging before Nova
is ready. Nova cannot update the controller: see the
[`open_evse`](https://github.com/OpenEVSE/open_evse) project.

ESP32-S3 builds exist for the emulator used in CI. They are not a hardware target.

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

## Roadmap to v1

A checked item has passed at least the host tests (L1). The notes below identify which
features have also been checked in the emulator or on hardware.

**Foundations**
- [x] RAPI codec, golden frames from the controller source, test relay
- [x] Emulated chain (firmware in esp-emu ↔ relay ↔ controller simulator) in CI
- [x] Runtime spikes measured on real boards: size, heap, TLS, OTA and rollback, Wi-Fi loss, RAPI latency
- [x] Bench controller checks and replay of real RAPI frames
- [x] Bench results for the selected runtime (`no_std`, esp-hal and Embassy)

**Core firmware**
- [x] Domain logic: RAPI link manager, constraint resolver, charger state, Normal/Off modes, user limit
- [x] Configuration model and HTTP API v1 handlers (host side)
- [x] Firmware control core on its own CPU core (single-core layout on chips before v3.0)
- [x] Configuration storage in flash, power-cut safe
- [x] Network: Wi-Fi with access-point fallback, DHCP, mDNS, time sync
- [x] HTTP server: API routes, command path, installer authentication and PIN, installer settings
- [x] WebSocket, factory reset and restart, watchdog, [local OTA updates](docs/en/installation.md#update-the-firmware) with automatic rollback (rollback checked on a 4 MB bench board)
- [x] Mobile-first web UI (French and English)
- [x] Developer console: live RAPI log and bounded controller commands
- [x] First-run setup: captive portal, Wi-Fi join without a restart, redirect to the new address
- [x] Emulated scenario suite; upstream → Nova switch over the air
- [x] Bench checks on real hardware without a vehicle (test charger, dev boards)
- [x] A restart of Nova while the controller is still booting no longer ends in a false "unsupported controller", which blocked the charge; checked by host tests
- [x] A stop made on the charger while its link to Nova comes back after a cut is kept; checked by host tests

**Energy management**
- [x] Single- or three-phase setting; power and energy meter computed by Nova
- [x] MQTT client: broker connection, raw measurement topics, minimal state publication
- [x] Meter input over MQTT (power, current per phase, voltage, power limit), with freshness per source
- [x] Measured grid voltage used by the energy meter and sent to the controller
- [x] Measurements page: every meter topic in one place, with its live value and direction ([guide](docs/en/home-meter.md))
- [x] Load shedding (optional): power limit and current limit per phase, fallback when the meter stops ([guide](docs/en/load-shedding.md))
- [x] Online help: a "?" next to a setting opens a short text read from GitHub, in English or French
- [x] A load shedding pause resumes by itself after Nova restarts, crashes or is updated
- [x] Solar charging (optional): charges with the power your panels would send to the grid, home battery included ([guide](docs/en/solar-charging.md)); checked on a charger without a vehicle, not yet in a home with panels
- [x] Session limits: stop a charge after a time or an energy, kept across a restart ([guide](docs/en/user-guide.md)); checked on a dev board with a simulated car, not yet with a real vehicle
- [x] Scheduled charging (optional): weekly slots, an energy goal, the sun outside the slots; and Boost, to charge now ([guide](docs/en/scheduled-charging.md)); checked on a dev board with a simulated car, not yet with a real vehicle
- [x] Random start (optional): each slot starts a few minutes later, so that all chargers do not start together ([guide](docs/en/scheduled-charging.md)); checked on a test charger without a vehicle

**Home Assistant and MQTT**
- [x] MQTT topics and device discovery (optional): Nova appears in Home Assistant by itself, and can be controlled from it ([guide](docs/en/home-assistant.md)); checked with a real Home Assistant, on a charger without a vehicle
- [x] Settings stored field by field in flash, so that a new optional setting needs no conversion; checked on a dev board and on a test charger
- [x] Vehicle data over MQTT (battery level, range, time left, the car's own limit), with a charge limit in state of charge or in range, km or miles ([guide](docs/en/vehicle.md)); checked with values sent by hand on a charger without a vehicle, not yet with a real vehicle
- [x] Vehicles that fall asleep while they wait (optional): Nova briefly switches the signal to the car off when a charge does not start, and can charge for 30 s at plug-in; both off by default ([guide](docs/en/vehicle.md#charging-does-not-resume)); the short charge checked with a real vehicle on a test charger, the wake only with a simulated car
- [x] Meter and vehicle values over HTTP, without a broker: each value has its own source, MQTT or HTTP, and a token that can only send them ([guide](docs/en/home-meter.md#send-the-values-over-http)); checked in the emulator, and by the owner on a charger and with a vehicle
- [ ] "Nova HA" integration (HACS): later, if MQTT discovery leaves a need for it

**Hardware, interface and access**
- [x] Nova icon (the "N") in the browser tab, on the phone's home screen and while the page loads
- [x] Installable as a phone app from its own page when opened over https, through your own reverse proxy (checked on Android; iPhone not yet)
- [x] Status light: the colour LEDs of the Wi-Fi board show the state, dimmed after a while without a change ([guide](docs/en/user-guide.md)); seen on a test charger without a vehicle
- [x] The charger's two-line screen: Nova can write the state, its figures and the address of the web page on it, in English or French, with the colours of the light, dark at rest or always lit; off by default ([guide](docs/en/user-guide.md#the-chargers-screen)); seen on a test charger without a vehicle
- [x] Charging reserved to people with a badge (RFID, PN532 reader): a badge starts and stops the charge, also without a network; the start without a badge, from the page or MQTT, is an option; off by default ([guide](docs/en/badges.md)); checked on a test charger without a vehicle, not yet with a real vehicle
- [x] Lost password or changed router: the button of the Wi-Fi board opens the charger's own Wi-Fi for 5 minutes, or erases everything after a confirmation, with no car plugged in ([guide](docs/en/installation.md#the-button-of-the-wi-fi-board)); checked on a board with a simulated controller, not yet inside a charger
- [x] Installer session kept when the page is reloaded, and a padlock in the header to end it from any page
- [x] Smaller web UI: compact styles, and the size of every UI change reported
- [x] A click or a tap outside a window (Boost, charge limit, help and the like) closes it
- [x] The progress bar of a firmware update shows what the charger has received
- [x] Charger health: the controller's fault counters and safety checks, the name of each fault, and a message when a hot charger lowers its current ([guide](docs/en/troubleshooting.md#the-charger-health)); checked on a test charger, the heat only in the emulator
- [x] Charger status warns when the controller is older than 8.2.3, and says what can go wrong ([guide](docs/en/installation.md#before-you-install-nova)); checked in browsers with a simulated version
- [x] The status block of the Charge screen is a gauge: it fills with the car's battery or the progress of the limit, with the icon and the colour of the state; checked in browsers, not yet with a real vehicle
- [x] Rounded figures: whole amperes for what the car may take, one decimal elsewhere, and the current under the power; the details say that the link is in order and what the cable carries at least; checked on a charger in use with a real vehicle
- [x] The maximum currents of the circuit, the controller and the hardware are set with sliders that stop at what the charger and the circuit allow; the page keeps the settings of Nova and those of the controller apart, and warns while the controller is still above the circuit ([guide](docs/en/charger-settings.md)); seen on a test charger
- [x] Detection of the maximum current of a removable cable (optional, controller 9.0 or later) ([guide](docs/en/charger-settings.md)); checked on a test charger without a vehicle
- [x] Settings grouped by subject, and the installer chooses which pages ask for the password ([guide](docs/en/installation.md)); checked on a test charger
- [x] Settings of the controller for the installer: maximum current, safety checks, calibration of the current sensor, restart of the controller ([guide](docs/en/charger-settings.md)); checked on a test charger without a vehicle
- [x] History of the last 50 charges: date, energy and charging time, kept over restarts, updates and power cuts ([guide](docs/en/user-guide.md#history)); checked on a dev board with a simulated car, not yet with a real vehicle

**Reliability and security**
- [x] Smaller firmware image: log records and crash locations that nobody could see are left out (38 KB); checked by host tests and in the emulator
- [x] Smaller mDNS responder of our own (34 KB less), which also recovers when a device asks for the name then leaves the network
- [x] One shared JSON reader and writer for every page and command (51 KB less); checked on a test charger
- [x] After a controller reboot, the current Nova sends again never exceeds what is allowed at that moment; checked by host tests
- [x] All HTTP routes in one readable table, each row naming the access it asks for; checked by host tests and the whole emulator suite
- [x] After a restart or an update during its own pause, Nova resumes the charge by itself on controllers without a front button too; checked on a test charger
- [x] A restart asked by the user waits up to 10 s, instead of 2 s, for what is still to be saved, so slow flash loses nothing; checked in the emulator, and on a test charger with a setting
- [x] A current limit, a schedule or a session limit changed just before a restart or an update is kept; checked in the emulator with a restart, and on a test charger with the current
- [x] Home Assistant shows whether a badge is awaited, and its card can start the charge without one when the installer allows it; checked in the emulator, the card's button not yet recorded with a real vehicle
- [x] The badge reader keeps working after a restart, an update or a login: Nova no longer cuts an exchange with it, and looks for a badge twice per second; checked in the emulator, and on a test charger with a badge, two updates and five restarts (the fault was rare, a longer use will tell)
- [x] The code that locks shared data is in the image once instead of at every use (13 KB less); saves checked on a test charger, the fine timing not measured
- [x] Every library brought up to date, except those that would make the firmware larger or are not ready yet; checked by the whole emulator suite and on a test charger
- [x] Nova alone decides when the charger pauses: it releases the controller's start lock during every pause, without starting a charge, and a controller found asleep for no known reason stays paused until someone asks for the charge; checked in the emulator, and on a test charger without a vehicle
- [x] A pause asked by the user no longer ends when the controller wakes by itself, or restarts unseen while the link comes back; checked by host tests
- [x] The settings can be saved as a file from the Firmware page, and restored with a list of what will change; passwords, badges and the controller's own settings stay out of it ([guide](docs/en/installation.md#save-and-restore-the-settings)); checked on a dev board and a test charger
- [x] A controller is recognised by its version number, whatever its build (9.4.3 included), and lowering its maximum current never puts the old current back; checked by host tests, the display on a charger with 9.4.3
- [x] An overrun signal from the electricity meter (optional, over MQTT or HTTP): when the readings are late, the car goes down to 6 A after 15 s, and pauses only if no good reading shows that this is enough; checked on a real charger with a car (6 A within 20 s, back by itself), the pause in the emulator
- [x] The Charge screen always says whether the car is plugged in, and the light and the charger's screen wake as soon as it is unplugged; checked on a real charger with a car
- [x] Manual start (optional): a car that is plugged in waits for Start, from the page, Home Assistant or the front button, and a started charge goes on by itself after a power cut; the wait and Start checked on a real charger with a car, the power cuts and the front button in the emulator
- [ ] Security review of the integrated firmware and its interfaces
- [x] Long runs: several days on a test charger, with updates in between, without a problem seen; floods and flash wear tested by hand in the emulator
- [x] User and installer documentation in English and French, with a [guide to switch from the original firmware](docs/en/switch-to-nova.md) and to go back
- [x] Validation with a real vehicle on a real charger (Hyundai Ioniq 5): start, stop, pause, limits, schedule, load shedding, restarts and updates; the loss of communication tried on a dev board with a simulated controller

Nova v1 checks the uploaded image and can roll back a failed update. It does not verify a publisher
signature. Only install files from a trusted source. See the [update guide](docs/en/installation.md#update-the-firmware).

After v1: TLS, OCPP 1.6J, TFT displays. Further out: Ethernet, and an open Rust Wi-Fi driver if one
matures.

## Contributing

Feature work goes through OpenSpec: a change proposal in `openspec/changes/` (proposal, design, specs
with scenarios, tasks) comes before any code. Changes touching RAPI, charging current, authorization or
energy management get a dedicated safety review.

The upstream OpenEVSE repositories are used as references for behaviour and protocol facts only; no
code is copied from them.

## License

[GPL-3.0](LICENSE).
