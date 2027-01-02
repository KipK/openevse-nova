# OpenEVSE Nova

**An alternative firmware for the Wi-Fi board of [OpenEVSE](https://www.openevse.com/) chargers.** Nearly all the
features you know from the original firmware, rebuilt from scratch in Rust.

**[Switch to Nova](docs/en/switch-to-nova.md) · [Install by USB from your browser](https://kipk.github.io/openevse-nova/install/) · [Home Assistant card](https://github.com/KipK/openevse-nova-card) · [API](api/README.md)**

**Guides:** [English](docs/en/README.md) · [Français](docs/fr/README.md) · [Español](docs/es/README.md) · [Deutsch](docs/de/README.md) · [Čeština](docs/cs/README.md) · [Nederlands](docs/nl/README.md) · [Italiano](docs/it/README.md) · [Português](docs/pt/README.md) · [Magyar](docs/hu/README.md) · [简体中文](docs/zh/README.md) · [日本語](docs/ja/README.md) · [한국어](docs/ko/README.md)

<table align="center">
  <tr><th colspan="2">Nova on a computer, day and night</th></tr>
  <tr>
    <td><img src="docs/images/desktop-light.png" alt="Charging screen on a computer, light theme: menu on the left, the charge in the middle, the current limit on the right" width="400"></td>
    <td><img src="docs/images/desktop-dark.png" alt="Charging screen on a computer, dark theme, in Solar mode: 2.5 kW, following the sun up to 11 A" width="400"></td>
  </tr>
</table>

<table align="center">
  <tr>
    <th colspan="2">Nova on a phone</th>
    <th><a href="https://github.com/KipK/openevse-nova-card">The card for Home Assistant</a></th>
  </tr>
  <tr>
    <td><img src="docs/images/charge-light.png" alt="Charging screen, light theme: a block filled with the battery of the car up to 62 %, power, allowed maximum, session energy, charging time, mode and pause button" width="250"></td>
    <td><img src="docs/images/charge-dark.png" alt="Charging screen, dark theme, in Solar mode: 2.5 kW, following the sun up to 11 A, with Pause and Boost" width="250"></td>
    <td><a href="https://github.com/KipK/openevse-nova-card"><img src="docs/images/home-assistant-card.png" alt="The Home Assistant card: charging from the sun at 2.5 kW, car battery at 64 % with a limit of 80 %, current slider, mode, pause and Boost" width="250"></a></td>
  </tr>
</table>

> **The first release is in preparation.** Nova is an independent community project, not affiliated with or endorsed by
> OpenEVSE Inc.

## Where Nova comes from

The [original OpenEVSE WiFi firmware](https://github.com/OpenEVSE/openevse_esp32_firmware) already does most of what you
will find here, and it runs on more hardware. Solar charging, load management, schedules, Boost: these ideas, and
years of experience with real chargers, come from it and from its contributors. Thank you to them.

Nova is not a fork. It asks another question: what would this firmware look like if it were designed today, from an
empty page? The code, the web page, the API and the way charging decisions are made are all new.

## The same essentials

If you use the original firmware, you will feel at home:
[solar charging](docs/en/solar-charging.md), [load shedding](docs/en/load-shedding.md) (the current shaper),
[weekly schedules](docs/en/scheduled-charging.md), [Boost](docs/en/scheduled-charging.md#i-need-the-car-now),
[limits](docs/en/user-guide.md#stop-this-charge-after-a-time-or-an-energy) in time, energy, battery or range,
[your car's battery](docs/en/vehicle.md), [badges](docs/en/badges.md), [history](docs/en/user-guide.md#history), values
over [MQTT](docs/en/home-meter.md), [encrypted](docs/en/home-meter.md#encrypt-the-connection) if you wish, or HTTP,
[updates](docs/en/user-guide.md#update-nova) that the charger downloads from GitHub or that you send from the browser.
No account and no cloud, as before.

[What each feature is called in Nova](docs/en/switch-to-nova.md#what-changes)

## What is different

### In use

- **One screen for the daily use.** It always says why charging waits or slows down. An option that you do not use stays
  out of sight.
- **The lowest limit wins.** The original firmware ranks its features by priority, and the first one decides. Nova
  applies every limit at once: circuit, cable, house, sun, your own choice. None can raise the current above another.
- **[Your language](docs/en/user-guide.md#choose-your-language)**: the page speaks English, and eleven more languages are one press away.
- **[Load shedding](docs/en/load-shedding.md) phase by phase**, when your meter gives the current of each one. Nova also
  takes the [limit exceeded](docs/en/home-meter.md#send-the-limit-exceeded-signal) signal of the meters that have one.
- **[Solar charging with a home battery](docs/en/solar-charging.md#home-battery)**: you choose whether the battery or the
  car comes first.
- **[Home Assistant](docs/en/home-assistant.md) without an integration to install**: the charger appears by itself over
  MQTT, with a [dashboard card](https://github.com/KipK/openevse-nova-card) of its own.
- **[A password where you want it](docs/en/installation.md#choose-which-pages-ask-for-the-password)**: you choose the
  pages that ask for it.
- **[A new API](api/README.md)**, documented from end to end: HTTP, WebSocket and [MQTT](api/mqtt.md)
  ([browse it](https://redocly.github.io/redoc/?nocors&url=https://raw.githubusercontent.com/KipK/openevse-nova/main/api/openapi.yaml)).

### Inside

- **No operating system.** The original firmware runs on ESP-IDF, FreeRTOS and Arduino libraries. Nova runs directly on
  the chip, with only the small Rust scheduler that the Wi-Fi driver needs. Waiting for the network, the flash or the
  controller costs almost no memory.
- **Charging is a pure state machine.** Readings, commands and the time go in, decisions come out. This code knows
  nothing of the hardware or the network, so thousands of situations are replayed on a PC in seconds, and the very same
  code then runs in the charger. It has a processor core of its own, away from the web page and the network
  ([except on older ESP32 chips](#older-esp32-chips-everything-on-one-core)).
- **Memory is planned in advance.** Tasks and their stacks are sized when the firmware is built, and the build fails
  if the stack or the image no longer fits. When memory runs short, the web page or an update is told to try again; the
  charge goes on.
- **Whole families of crashes are gone.** Apart from a few marked lines that touch the hardware, Rust refuses to build
  a program that uses freed memory, or in which two tasks change the same data at once. Writing past the end of a
  buffer stops the program instead of silently corrupting something else. Nova then restarts by itself, and the
  controller protects the charge meanwhile.

Espressif's Wi-Fi driver is still C, and some bugs are possible in any language.
**[The details, and the limits](#why-bare-metal-async-rust)**

### Older ESP32 chips: everything on one core

The ESP32 has two processor cores. Normally, Nova gives one to charging and the other to the network and the web page.

Chips made before revision 3.0 have a hardware fault, which Espressif documents as
[erratum CPU-3.10](https://docs.espressif.com/projects/esp-chip-errata/en/latest/esp32/03-errata-description/index.html#cpu-3-10-when-each-cpu-reads-certain-different-address-spaces-simultaneously-a-read-error-may-occur): when both cores read certain
registers at the same moment, one of them can get a wrong value. A wrong value in the middle of an exchange with the
controller is not acceptable in a charger.

ESP-IDF, under the original firmware, has a workaround for it. The Rust libraries that Nova is built on do not, and do
not officially support these chips. So Nova takes the sure way: **the second core never starts, and the fault cannot
happen.**

- **Nothing to set.** Nova reads the revision of the chip when it starts, and chooses by itself. The file to install is
  the same.
- **The same features**, and the same charging code.
- **Charging still comes first.** It runs at the highest priority and interrupts the web page and the network whenever
  it needs the processor.

## What Nova does not do

Keep the original firmware if you need one of these:

- OCPP, Emoncms, a Tesla account, current sharing between several chargers;
- HTTPS for the charger's own page (a [reverse proxy](docs/en/https-access.md) at home can add it);
- wired Ethernet, a TFT screen, a badge reader other than the PN532;
- daily, monthly and yearly energy charts, or the history as a CSV file;
- your present automations as they are: the former API, MQTT topics and Home Assistant integration do not work with Nova.

Some of it is [planned](#what-comes-next). You can [go back](docs/en/switch-to-nova.md#go-back-to-the-original-firmware)
to the original firmware from your browser.

## Get Nova

Your charger needs the standard OpenEVSE Wi-Fi board and a controller in version 8.2.3 or later.

- **Your charger shows its web page:** [switch to Nova](docs/en/switch-to-nova.md) from there, with nothing to open. The
  guide also shows how to check your charger and how to go back.
- **A new board, or a charger that no longer answers:** the
  **[installation page](https://kipk.github.io/openevse-nova/install/)** writes Nova by USB, straight from Chrome, Edge or
  Opera on a computer. No file to choose: it recognises the 4 MB and 16 MB boards, and can update without erasing your
  settings. Read [the guide](docs/en/install-usb.md) first: the board has to be out of the charger.

Only install files from a trusted source: Nova checks that a file is sound, not who published it.

<details>
<summary><b>Supported hardware in detail</b></summary>

| Part | Support |
|---|---|
| WiFi module | Official `openevse_wifi_v1` boards: classic ESP32, 4 MB and 16 MB flash, chip revision 1.0 or later ([one core in use](#older-esp32-chips-everything-on-one-core) before 3.0) |
| Network | Wi-Fi, with the charger's own access point as a fallback |
| Display | 16×2 character LCD driven by the controller |
| Badge reader (optional) | PN532 on I2C (address 0x24, SDA GPIO21, SCL GPIO22), for 13.56 MHz ISO 14443-A badges such as MIFARE |
| Controller firmware | 8.2.3 or later, v9.x included (RAPI 5.2.1 / 6.0.0) |
| Flash layout | Same partition tables as the original firmware, so you can switch over the air in both directions |

Older controllers must be [updated first](https://github.com/OpenEVSE/open_evse). Up to 8.2.0 the standard builds have
no heartbeat supervision, and Nova does not charge without it. Up to 8.2.1 they also lack the boot lock, which keeps a
controller that has just restarted from charging before Nova is ready.

</details>

## Safety

An OpenEVSE charger has two processors. The **controller** owns electrical safety: pilot signal, relays, ground fault and
stuck-relay checks, temperature. The **Wi-Fi board** brings the network and the comfort. **Nova, like the original
firmware, runs on the Wi-Fi board only.** The controller keeps its own firmware, unchanged, and has the last word.

- **Old data expires.** A meter or a car that goes silent is not trusted for ever.
- **Failure is planned for.** If Nova stops or loses the controller, the controller lowers the charge to 6 A by itself.
- **Charging rules are tested** on a PC, then on an emulated ESP32 facing a simulated controller, and tried with a real
  car on a real charger.

## What comes next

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
  with its own code (`crates/api/src/mdns.rs`);
- **embedded-tls** opens the encrypted connections, TLS 1.3 only, for MQTT, updates and languages. Nova uses
  [its own copy](https://github.com/KipK/embedded-tls) until
  [one correction](https://github.com/embassy-rs/embedded-tls/pull/245) is published.

### What `no_std` gives

- **One language and one compiler for the whole program.** There is no C SDK to wrap and no FFI
  glue to keep in sync. The borrow checker covers everything, from the RAPI parser to the HTTP
  server and the flash storage. Safe Rust rules out use-after-free and data races at compile time,
  and an out-of-bounds index stops with a checked panic instead of silently corrupting memory.
- **Nothing hidden.** Every task, buffer and stack is declared in the source and sized at build
  time. The RAM budget is part of the design, and the build checks it:
  - the linker refuses a main stack under 32 KB;
  - the build refuses an image over its size gate.
- **Small and reproducible images.** The release image is about 1.6 MB today. That covers Wi-Fi
  with access-point fallback, DHCP, mDNS, SNTP, MQTT, TLS 1.3, power-cut-safe storage, the HTTP and
  WebSocket API, the web UI, updates from GitHub or from a file, load shedding, solar and
  scheduled charging, session limits, access by badge, and the history of the last charges.
  Two builds of the same commit from the same path are byte-identical.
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
  the link to the controller. On chips before revision 3.0 it is the highest-priority thread of the
  [only core in use](#older-esp32-chips-everything-on-one-core).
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
| `web-ui/` | The web UI (Svelte 5), embedded in the firmware with its English texts; the other languages are downloaded on demand. Has its own [README](web-ui/README.md) |
| `usb-page/` | The page of the site that installs Nova by USB from a browser (Svelte 5, `esptool-js`) |
| `ui/` | Early web UI mockups |
| `docs/` | User documentation in [English](docs/en/README.md) (`docs/en/`) and the eleven other languages of the page (`docs/<code>/`), its pictures (`docs/images/`), and `docs/help/`, the short texts behind the "?" of the web UI |
| `tools/nova-rapi-relay/` | Python test relay between the emulated ESP32 UART and the controller simulator, with fault injection and real-controller framing |
| `tools/check.sh` | Runs locally the CI jobs that the changed files concern |
| `tools/nova-nvs/` | Host tool that builds and inspects `nvs` images (provisioning, test fixtures) |
| `tests/golden/` | Reference RAPI frames derived from the controller source (v8.2 and v9.0), replayed by the codec tests |
| `tests/l2/` | Emulated end-to-end suite: firmware in `esp-emu` ↔ relay ↔ [OpenEVSE_Emulator](https://github.com/jeremypoulter/OpenEVSE_Emulator) |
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
and install commands are in [`firmware/esp32/TOOLCHAIN.md`](firmware/esp32/TOOLCHAIN.md). Image kinds and size gates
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
