## Why

Owner, 2026-12-26: bring the libraries of the project up to date. An inventory of that day shows that the radio and hardware crates (`esp-hal` 1.3.0, `esp-radio` 1.0.0-rc.0, `esp-rtos` 0.5.0, `esp-storage` 0.11.0), `embassy-net`, `embassy-executor` and the map of stored records are already the latest. What is behind is small. No update removes a second copy of code from the firmware: the image linked one `sha2` compression before, and `embassy-sync` 0.8 has to stay.

## What Changes

| Where | From | To | Note |
|---|---|---|---|
| `api`: `sha2`, `hmac`; `nvs-map`: `sha2` | 0.10.9, 0.12.1 | 0.11.3, 0.13.0 | installer PIN hash and digest of the OTA image; `esp-hal` already depends on `sha2` 0.11; compact rounds (`build.sh`) |
| Firmware: `rtos-trace` | 0.2.0 | 0.2.1 | optional, test images |
| Both `Cargo.lock` | | compatible releases | `serde`, `thiserror`, `lhash` 1.2.0 and others |
| Web UI: `svelte`, `vite`, `@sveltejs/vite-plugin-svelte`, `svelte-check`, `@playwright/test` | | latest | |

Not changed: TypeScript, which stays on 6.x until Svelte declares version 7 stable for its tools (owner's rule); the Rust and Xtensa toolchains (Xtensa 1.100.0.0 is the latest one published), the frozen spikes, the emulator and simulator images of the L2 suite. `heapless` and `serde-json-core` are in `shared-json-codec`. `embassy-sync` stays on 0.8.0: `embassy-net`, `esp-sync`, `embassy-embedded-hal` and `esp-hal` require it, so 0.9.0 would not leave one copy and costs 2,480 B (task 1.3); to take up again when `embassy-net` moves.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

None (`skip_specs`): no requirement changes.

## Impact

- `Cargo.toml` and `Cargo.lock` of the workspace and of the firmware, `crates/api/src/pin.rs`, `crates/nvs-map`, `firmware/esp32/build.sh`, `web-ui/package.json` and its lock file, the built UI.
- The stored PIN hash must stay valid and a corrupted OTA image must still be refused: safety review of the `sha2` and `hmac` update.
- Comes last, after `shared-locks`, so that the size changes are measured on unchanged libraries.
