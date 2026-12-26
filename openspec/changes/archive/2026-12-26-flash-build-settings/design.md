# Design

## Context

See proposal.md for motivation and sizes. Facts that shape the approach, read at `ad665f1c`:

- `firmware/esp32/src/main.rs:173` calls `logger::init(LevelFilter::Info)` for every image kind, and `logger.rs:124` is the only caller of `log::set_max_level`: no hook, setting or route raises the level.
- Nova's firmware and domain crates contain no `debug!` or `trace!` call. The records come from dependencies (esp-radio, embassy, smoltcp, edge-*). No L2 test expects one.
- On `esp32`, esp-println is built `no-op` for every image kind, because UART0 is the controller's RAPI line (`firmware/esp32/Cargo.toml`, feature `esp32`). A panic prints nothing and `custom_halt` resets (`main.rs:101`). On `esp32s3` esp-println is `auto`, but the panic text does not reach the L2 logs (`tests/l2/test_image_validity.py:406`, `test_ota_rollback.py:130`).
- The `log` macros also record the caller's file and line (`log` 0.4.35, `src/__private_api.rs:109`). Nova's logger prints only the level, the target and the message (`logger.rs:85-92`), so losing them changes no line.
- `build.sh` replaces `RUSTFLAGS` for all kinds, and `alloc` and `core` are built from source (`build-std`), so a compiler flag set there reaches them too.

No crate under `crates/` is touched.

## Goals / Non-Goals

**Goals:** the smallest configuration change that removes output nobody can see; the same log setting in the images that are tested and the one that ships.

**Non-Goals:** a log level that can be changed at run time; new diagnostics for panics on the classic ESP32.

## Decisions

### D1. The log filter is a feature of the dependency, for every image kind

`log = { version = "=0.4.35", features = ["release_max_level_info"] }` in the firmware's `Cargo.toml`.

The size audit proposed it for `release` only, through `build.sh`, to keep traces in test images. Those traces cannot be shown today (Info is fixed), so a separate setting would keep nothing and would make the tested image differ from the shipped one.

The feature acts only without debug assertions, so a dev-profile build keeps all levels. For a local investigation, remove the feature and raise the level in `main.rs`.

### D2. Panic locations are dropped by chip, not by image kind

`build.sh` adds `-Zlocation-detail=none` to `RUSTFLAGS` when the chip is `esp32`. On that chip no image kind can print a panic, and it is the only chip that ships.

Alternatives: dropping them on `esp32s3` too would gain nothing, since that image never ships, and would take the location from a developer who reads its console; an immediate-abort panic would remove more, but skips the panic handler and so `custom_halt`, on which the restart after a panic depends.

### D3. No permanent check of the gain

The size report of each build shows the image size. A toolchain that removes or renames the flag fails the build, so it cannot be lost silently that way.

## Failure modes

| Case | Behaviour |
|---|---|
| Panic on the classic ESP32 | Unchanged: nothing printed, reset by `custom_halt` |
| Panic on the ESP32-S3 | Unchanged: its image keeps the locations |
| Stale data, comms loss, reboot | Not affected: no run-time logic changes |

## Risks / Trade-offs

- [`-Zlocation-detail` is an unstable compiler option] → the toolchain is pinned (1.100.0.0); `spikes/TOOLCHAIN.md` names the flag among the things to check on an upgrade.
- [Someone later wires panics to a console on the classic ESP32 and finds no location] → the README and the comment in `build.sh` give the reason and the flag to remove.
- [The compiler lays out the code differently, which can move stack use or timing] → the L2 smoke. No check on a board (owner, 2026-12-26): the next image installed on one covers it.

## Migration Plan

An ordinary OTA update. Rollback: the previous image, as for any update. Nothing stored changes.
