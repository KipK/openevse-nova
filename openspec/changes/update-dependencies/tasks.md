No `design.md`: no design choice. Each task is a commit of its own, so that one update can be dropped alone.

## 1. Rust

- [x] 1.1 Read the changelog of each direct dependency that moves. Check: every breaking or behaviour change that concerns Nova is written here
  Done 2026-12-26.
  `embassy-sync` 0.9.0, breaking for Nova: a raw mutex implements `ScopedRawMutex` and `ConstInit`, no more `RawMutex`; the blocking `Mutex` hands out `&mut` and must not be locked again from inside (a second lock panics, so `raw_lock.rs` would need its own flag: its critical section alone is reentrant); `lock(Cell::get)` no longer compiles (9 sites); `AtomicWaker` takes no critical section and must be registered on every poll (`net.rs`). `Signal` now wakes outside its lock; `Channel`, `Pipe` and the async `Mutex` only lose their inner `RefCell`.
  `sha2` 0.11 and `hmac` 0.13 (`digest` 0.11): `new_from_slice` comes from the `KeyInit` trait; `finalize` returns a `hybrid_array::Array`; the software backend unrolls the rounds by default (`compact` is a `--cfg`); no hardware backend for Xtensa before or after (the SHA peripheral is `esp-hal`'s own driver, not used by this crate).
  `rtos-trace` 0.2.1: documentation only. `serde` 1.0.230, `thiserror` 2.0.24 (format strings of derives), `lhash` 1.2.0 (new `opt-code-size` feature, off; SHA-1 unchanged), `block-buffer` 0.12.3, `hybrid-array` 0.4.16: nothing for Nova.
- [x] 1.2 Compatible releases in both lock files, `rtos-trace` 0.2.1. Check: workspace tests, clippy on `release esp32` and `test esp32s3`, size [L1]
  Done 2026-12-26: `release esp32` 1,242,608 to 1,242,704 B (+96 B, of which IRAM +68 B), `.data`, `.bss` and main stack unchanged (12,468, 148,208, 35,920 B). Workspace tests 3,422 passed, 7 ignored; clippy clean on the workspace, `release esp32` and `test esp32s3`; both `cargo fmt` clean [L1]
- [ ] 1.3 `embassy-sync` 0.9.0. Check: one copy left in `release esp32`; signals and channels keep their behaviour by the changelog and the source; size and static RAM [L1]
  Not done, 2026-12-26, recommended to drop. The check cannot pass: `embassy-net` 0.9.1, `esp-sync` 0.4.0, `embassy-embedded-hal` 0.6.0 and `esp-hal` 1.3.0 still require 0.8, so two copies stay. Tried on `release esp32` with the lock ported and not committed: image 1,242,704 to 1,245,184 B (+2,480 B), `.data` +144 B, `.bss` +128 B, main stack -272 B [L1]. To take up again when `embassy-net` moves to 0.9
- [x] 1.4 `sha2` 0.11.3 and `hmac` 0.13.0. Check: known-answer tests of the PIN hash unchanged, a hash stored by the present release is accepted, the time of a login step on the target does not grow (L2 timing or `/debug/stats`), size [L1, L2]
  Done 2026-12-26: `nvs-map` (digest of the OTA image) moved too, one `sha2` is left. Known answers (two stored records, one image digest, computed with Python) pass before and after [L1]. On esp-emu esp32s3 (indicative timing), with an `nvs` image written before the update: login accepted, wrong PIN 401, PIN change and new login accepted; 1,000 iterations 51.27 to 45.17 ms, login of 5,000 256.4 to 225.8 ms (median of 20); main stack high water 18,076 B and heap (78,888 free, 73,576 minimum) the same; an OTA upload with a corrupted digest refused (`sha256`), the intact one installed and booted [L2]. **Cost: `release esp32` 1,242,704 to 1,253,120 B (+10,416 B)**: the 0.11 compression unrolls its 64 rounds (2,856 to 12,975 B); `.data` same, `.bss` -16 B, main stack +16 B [L1]. Tried and not kept: `--cfg sha2_backend_soft="compact"` in `build.sh` gives -2,080 B but a step of 54.88 ms (+7 %); with `[profile.release.package.sha2] opt-level = 3` as well, -1,200 B and 52.50 ms (+2.4 %). Not measured on the classic ESP32 [L3, 4.1]

## 2. Web UI

- [ ] 2.1 Every package but TypeScript, which stays on 6.x. Check: `npm run check`, `npm test`, build, e2e on chromium, `tools/ui-size.sh origin/main`; an update that costs more than 500 B of the UI budget is reported to the owner [L1]

## 3. Reviews and checks

- [ ] 3.1 One code review; `safety-reviewer` on 1.4. Check: no open finding
- [ ] 3.2 `tools/check.sh --all` on the final tree. Check: every job passes [L1, L2]

## 4. Hardware (owner)

- [ ] 4.1 On the test charger: update to the image, log in with the present PIN, Wi-Fi and MQTT connected, a mode change from the page and one from Home Assistant, then 24 h of normal use. Check: no unexpected restart in the state document's uptime [L3]
