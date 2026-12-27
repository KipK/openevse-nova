No `design.md`: no design choice. Each task is a commit of its own, so that one update can be dropped alone.

## 1. Rust

- [x] 1.1 Read the changelog of each direct dependency that moves. Check: every breaking or behaviour change that concerns Nova is written here
  Done 2026-12-26.
  `embassy-sync` 0.9.0, breaking for Nova: a raw mutex implements `ScopedRawMutex` and `ConstInit`, no more `RawMutex`; the blocking `Mutex` hands out `&mut` and must not be locked again from inside (a second lock panics, so `raw_lock.rs` would need its own flag: its critical section alone is reentrant); `lock(Cell::get)` no longer compiles (9 sites); `AtomicWaker` takes no critical section and must be registered on every poll (`net.rs`). `Signal` now wakes outside its lock; `Channel`, `Pipe` and the async `Mutex` only lose their inner `RefCell`.
  `sha2` 0.11 and `hmac` 0.13 (`digest` 0.11): `new_from_slice` comes from the `KeyInit` trait; `finalize` returns a `hybrid_array::Array`; the software backend unrolls the rounds by default (`compact` is a `--cfg`); no hardware backend for Xtensa before or after (the SHA peripheral is `esp-hal`'s own driver, not used by this crate).
  `rtos-trace` 0.2.1: documentation only. `serde` 1.0.230, `thiserror` 2.0.24 (format strings of derives), `lhash` 1.2.0 (new `opt-code-size` feature, off; SHA-1 unchanged), `block-buffer` 0.12.3, `hybrid-array` 0.4.16: nothing for Nova.
- [x] 1.2 Compatible releases in both lock files, `rtos-trace` 0.2.1. Check: workspace tests, clippy on `release esp32` and `test esp32s3`, size [L1]
  Done 2026-12-26: `release esp32` 1,242,608 to 1,242,704 B (+96 B, of which IRAM +68 B), `.data`, `.bss` and main stack unchanged (12,468, 148,208, 35,920 B). Workspace tests 3,422 passed, 7 ignored; clippy clean on the workspace, `release esp32` and `test esp32s3`; both `cargo fmt` clean [L1]
  The workspace lock file has a second copy of `windows-sys` and `windows-link` (from `rustix`, a test dependency): Windows hosts only, nothing in the firmware.
- [x] 1.3 `embassy-sync` 0.9.0: dropped
  Dropped 2026-12-26, nothing committed. It cannot leave one copy: `embassy-net` 0.9.1, `esp-sync` 0.4.0, `embassy-embedded-hal` 0.6.0 and `esp-hal` 1.3.0 still require 0.8. Tried on `release esp32` with the lock ported: image 1,242,704 to 1,245,184 B (+2,480 B), `.data` +144 B, `.bss` +128 B, main stack -272 B [L1]. It also makes the blocking `Mutex` refuse a second lock from inside, which would need a flag in `raw_lock.rs` and a check of every lock site. To take up again when `embassy-net` moves to 0.9
- [x] 1.4 `sha2` 0.11.3 and `hmac` 0.13.0. Check: known-answer tests of the PIN hash unchanged, a hash stored by the present release is accepted, a login step on the target grows by 10 % at most (L2 timing), size [L1, L2]
  Done 2026-12-26: `nvs-map` (digest of the OTA image) moved too, one `sha2` is left. `build.sh` sets `--cfg sha2_backend_soft="compact"`: the default unrolls the 64 rounds (`release esp32` 1,253,120 B, +10,416 B, login 225.8 ms). Known answers (two stored records, one image digest, computed with Python) pass before and after [L1]. `release esp32` 1,242,704 to 1,240,624 B (-2,080 B), `sha2` compression 2,856 to 482 B, `.data` same, `.bss` -16 B, main stack +16 B [L1]. On esp-emu esp32s3 (indicative timing), with an `nvs` image written by the code from before the change: stored PIN accepted, wrong PIN 401, PIN change and new PIN accepted; 1,000 iterations 51.27 to 54.88 ms (+7.0 %), login of 5,000 256.4 to 274.4 ms (+18 ms, median); main stack high water 18,076 B as before; an OTA upload with a corrupted digest refused (`sha256`), the intact one installed and booted [L2]. Not measured on the classic ESP32 [L3, 4.1]
  A host has its own SHA-256 code: the known answers of the code that ships run with `RUSTFLAGS='--cfg sha2_backend="soft" --cfg sha2_backend_soft="compact"' cargo test -p api -p nvs-map` (every test of both crates passes, 2026-12-26 [L1]); run it again at the next update of `sha2`.

## 2. Web UI

- [x] 2.1 Every package but TypeScript, which stays on 6.x. Check: `npm run check`, `npm test`, build, e2e on chromium, `tools/ui-size.sh origin/main`; an update that costs more than 500 B of the UI budget is reported to the owner [L1]
  Done 2026-12-26: `svelte` 5.61.0 to 5.63.0, `vite` 8.4.3 to 8.4.6, `@sveltejs/vite-plugin-svelte` 7.3.3 to 7.4.0, `svelte-check` 4.8.0 to 4.8.2, `@playwright/test` 1.66.0 to 1.66.1 (Chromium 161, no pin to move). UI 116,224 to 115,378 B gzip (-846 B, 3,406 B left). `npm ci`, check, 1,001 unit tests, fixtures, build and 139 chromium e2e passed with `TZ=UTC`; screenshots of the old and new builds differ only by rendering noise; `npm audit` finds nothing. `svelte` 5.62 deprecates `class:` and `{@const}`: 52 warnings, no error, sources left as they are. Firefox and WebKit not run [L1]

## 3. Reviews and checks

- [x] 3.1 One code review; `safety-reviewer` on 1.4. Check: no open finding
  Rust part done 2026-12-26: both go, no high or medium finding, the low ones applied. The web UI commit was read by the coordinator: versions, their origin in the lock file, the rebuilt asset only.
- [x] 3.2 `tools/check.sh --all` on the final tree. Check: every job passes [L1, L2]
  Done 2026-12-26 on the tree with `shared-locks`: all eight jobs pass in 1,142 s. `release esp32` 1,239,776 B [L1, L2]. The whole L2 suite was not run on this tree: the nightly on `main` does it.

## 4. Hardware (owner)

- [x] 4.1 On the test charger: update to the image, log in with the present PIN, Wi-Fi and MQTT connected, a mode change from the page and one from Home Assistant, then 24 h of normal use. Check: no unexpected restart in the state document's uptime [L3]
      Result (2026-12-27, build `bfd5036`): updated over the air, login with the present PIN, Wi-Fi and MQTT connected, one mode change from the page and one from Home Assistant. The 24 h of use were waived by the owner after 5 h (05:10 to 10:08) in which Home Assistant saw no loss of the unit: not run in full
