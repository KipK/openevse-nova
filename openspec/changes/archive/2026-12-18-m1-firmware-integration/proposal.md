# Proposal

## Why

The M1 domain crates (`rapi` link, `evse-core` `Charger`, `config` `ConfigManager`, `api`) are sans-IO and host-tested (L1), but no firmware image runs them. Every remaining M1 verification needs one: `m1-api-v1` group 8 (8.3–8.5 at L2), `m1-config` group 6, the "firmware integration" obligations those changes and their safety reviews left (command path, factory reset, installer applier, PIN writes, event stream, HTTP time bounds), and plan item M1-9 (L2 scenarios 1–7 of the emulation addendum §4). The runtime is provisionally esp-hal + Embassy, dual core (plan M1 note); the M0 spike `spikes/fw-nostd` proved the pieces but is disposable and bench-oriented.

## What Changes

- New firmware crate `firmware/esp32` (own Cargo workspace, outside the host workspace), started from `spikes/fw-nostd`. Kept: board pin map, console logger, dual-core start, Wi-Fi/embassy-net/AP DHCP/mDNS plumbing, panic-reset. Dropped: MQTT, TLS, OTA upload routes, `/status`, the WS echo, build-time credentials, `pin-bench`. The spike stays frozen as the M0 measurement reference until the runtime decision (m0-foundations 6.2).
- Task and core layout: the `Charger` and the RAPI UART on core 1 in one control task; network, HTTP/WS, configuration storage, SNTP and supervision on core 0. Cross-core traffic only through the shared `api::queue::Slots`, the installer `Applier` lock, bounded channels, a published snapshot and signals, each honouring the glue obligations of `m1-api-v1` and `m1-config`.
- Supervision: hardware watchdog fed only while both cores make progress; panic → reset; the running image marked valid after a healthy start (boot under the existing bootloader, spec §21.7).
- Configuration storage: one flash owner on core 0, the `nvs` partition located from the partition table, `sequential-storage` map backend, the other core parked per flash write or erase from inside the global critical section (so it is never parked holding a shared lock), upstream NVS data formatted on first boot, any other unreadable state kept fail-safe (no auto-format).
- Network: Wi-Fi station from the stored `system` record; a WPA2 provisioning access point with the default password `openevse`, changeable by the installer (owner Q1; immediately when no SSID is stored, after 60 s without station otherwise; station retries slowed while a setup client is connected); DHCP option 12 (hostname; no option 15, owner decision 2026-12-10); mDNS `<hostname>.local`; SNTP client driving `config::clock::SntpClient`. Wi-Fi scan is deferred to the Web UI change.
- HTTP/WS server (picoserve) binding `api::guard`/`route`/`render`, auth, reset, installer and `ws`, with read and write time bounds and a connection budget that keeps 4 HTTP connections for commands whatever the WebSocket count; an embedded-asset route serving a placeholder UI page with the D9 headers (the UI itself is a later change).
- `evse-core`: a hold on the local (front-button) resume while a factory reset runs; `config`: a `provisioning` record for the installer's access-point password (erased by a factory reset) and an accessor telling whether a user-settings write is due (a restart waits for a pending Off). All small, L1-tested.
- Two install paths (owner QA): OTA from an upstream firmware through upstream's `/update`, after which Nova formats the upstream `nvs` and comes up reachable on its access point with the default password; or USB. `tools/nova-nvs` writes an `nvs` image (home Wi-Fi, optional AP password) for USB installs on the bench, L2 runs and recovery.
- Size and RAM budgets: 1,474,560 B (75 % of the 4 MB OTA slot) for an image with TLS, and a build gate at 1,074,560 B without TLS, so TLS stays possible on 4 MB (owner Q3).
- L2 suite: scenarios 1–7, the `m1-api-v1` 8.3–8.5 scripts, the obligation checks (504 never applied, cancelled requests, WS `unknown` bound, reset during charge, reset with a dropped client), `m1-config` 6.4 and indicative 6.1/6.2; a test-only stall hook behind a cargo feature that release images never enable.

## Capabilities

### New Capabilities
- `firmware-runtime`: control isolated on its own core, command and state paths across cores, supervision and restart, image validity, test hooks, size and RAM budgets.
- `config-storage`: where and how configuration records live in flash, first-boot handling of foreign data, and the bound on control stalls caused by flash operations.
- `network`: Wi-Fi station and provisioning access point, DHCP hostname, mDNS, and the SNTP transport.
- `http-server`: connection budget, request and response time bounds, and how embedded UI assets are served.

### Modified Capabilities
None in `openspec/specs/`. Two additive values of the `EventButton` action enum in `api/openapi.yaml` (v1, additive): `resume_held` (a button resume refused during a factory reset) and `resume_cancelled` (a decided resume taken back before its frame, task 3.2); `m1-api-v1` consumers must tolerate unknown actions. Also additive (owner Q1, task 5.11): the installer route `PUT /api/v1/installer/ap-password` and the `StateWarning` value `ap_password_default`; and (design D17) the `StateWarning` value `storage_read_only`. `m1-config`: the factory reset also erases the AP password record, before the credentials. The in-flight capabilities `local-api`, `api-auth`, `config`, `wall-clock`, `charge-control` and `rapi-link` are consumed as written; this change only adds what their designs left to "firmware integration".

## Out of scope

- The web UI (M1 item 8), Wi-Fi scan and its endpoint (Web UI change), MQTT and HA (M3), Nova OTA upload and Nova → upstream switching (separate change, see design Q2, a prerequisite for installs outside the bench), TLS, OCPP and TFT (M6), the LCD (M4), import of upstream settings (design QB, OTA change). An upstream → Nova OTA switch is supported but loses the upstream Wi-Fi settings; the unit is set up again through its access point.
- The final runtime decision (m0-foundations 6.2, after the bench). Domain crates stay runtime-independent; an ESP-IDF fallback would rewrite only `firmware/esp32`.

## Safety impact

This change runs the safety path for the first time outside host tests.
- The control task must never wait on the network, flash or a lock held across an await; a stalled core 1 stops heartbeat pulses (link D7) and the watchdog restarts Nova.
- Flash writes and reads stall core 1 for one flash operation at a time, parked from inside the shared critical section while core 0 runs nothing else; the RAPI link tolerates the pause by retry (measured, `m1-config` 6.1/6.2).
- Storage that is neither blank, upstream nor readable stays read-only, so a corrupted map can never turn a commissioned unit into a fresh, claimable one.
- A restart waits until the configuration layer has seen the latest state and stored a pending mode Off.
- The factory-reset latch also holds the front-button resume (one press racing the latch can still resume once, then the reset's Off pauses).
- Release images refuse test hooks and emulator-only features by default; emulator-only features build only a separate `emu` image kind that is never flashed on hardware (its UART0 console never emits `$`), so on esp32 hardware nothing is ever printed on the controller's RAPI pins.
- Storage corruption, found at boot or at run time, makes the storage read-only until a reboot (run time) or a USB erase (boot), so retries never rewrite a damaged map.
- The provisioning AP is never open, but its default password `openevse` is public: anyone in range can join while it is up (no stored SSID, or 60 s without station). The claim, the PIN and the current caps still hold; a bystander can win the first claim during setup and gets user level while the AP is up. A warning shows while the default is in force; flagged for `safety-reviewer` (task 0.4).
- `safety-reviewer` reviews the design (task 0.2) and the control, storage and reset diffs. Behaviour is L2 at best here; every hardware claim stays L3 pending.

## Impact

- New `firmware/esp32/` (Xtensa only), `tools/nova-nvs/` (host, provisioning and L2), `tests/l2/` scenarios and scripts, `.github/workflows/l2.yml` jobs, `firmware/patches/embassy-net` (vendored patch, offered upstream).
- New firmware dependency: `sequential-storage` (the async flash adapter is a small wrapper of our own); everything else is already pinned by the spike.
- Small additions to `crates/evse-core` (local-resume hold) and `crates/config` (`provisioning` record, first-boot classifier, user-write-due accessor).
- `AGENTS.md` command table: firmware build, size gate, nvs image, L2 suite.
