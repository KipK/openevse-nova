---
name: nova-testing
description: Test strategy and commands for openevse-nova — L1 host tests, L2 emulated chain (esp-emu + OpenEVSE_Emulator + nova-rapi-relay + meter-feeder), L3 hardware checklist, golden RAPI frames, mandatory scenarios. Use when writing tests, running scenario suites or deciding what level a change was verified at.
---
# Nova testing

Full design: `.local/docs/openevse-nova-emulation-testing-addendum.md`.

## Levels
- **L1, host.** `cargo test` with a virtual clock and golden frames (`tests/golden/`). It covers domain, codec, algorithms, config and the API contract. Fast, and runs on every change.
- **L2, emulated.** The real firmware image runs in esp-emu (ESP32-S3) and talks through `tools/nova-rapi-relay` to OpenEVSE_Emulator (Docker, TCP 8023); `meter-feeder` drives grid and solar. It covers boot, network, API, MQTT, OTA, resync and fault injection.
- **L3, hardware.** Bench controller plus the spare charger. A human runs the checklist and reports the results. Agents never mark L3 done.

## Rules
- Each OpenSpec scenario → at least one test, named after it.
- Never tune the RAPI parser to OpenEVSE_Emulator quirks. Real golden frames win.
- Faults that are impossible in the emulator (heartbeat fallback timing, `$SB`, PP cable limit, `$AN` button) are L3.
- For energy scenarios, use the upstream PV days as data inputs: `../openevse_esp32_firmware/divert_sim/data/*.csv`.
- State the level reached in every report: "verified L1+L2, L3 pending".

## Mandatory L2 scenarios
Boot/resync, plug→charge→unplug, user limit down/up, controller reboot, Nova reboot, RAPI link cut, corrupted frames, injected faults, solar ramps, shedding step, stale meter while solar alive, MQTT/Wi-Fi down, OTA plus rollback, HA contract. Details are in addendum §4.

## Waiting for a run
Run `tests/l2/ci-run.sh` or `build.sh` with the Bash tool's `run_in_background` and wait for its notification. Never wait with `until ! pgrep -f "ci-run.sh ..."`: the loop matches itself and never ends. To poll, append `echo "exit=$?" >> log` to the command and wait for that line under a `timeout`. Stop every loop you started before reporting.

## Debug console
To read Nova's log and the RAPI frames of a unit (stream, no token) or to send it console commands (`$GE`, `$SC n V`), follow the "Debug console" recipe in `tests/l2/README.md`; `tests/l2/hold_unit.py` holds an L2 unit to try it on. It is L2 evidence only.
