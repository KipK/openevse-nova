# Tasks

## 1. Build settings

- [x] 1.1 Build `release esp32` at the starting commit for the reference size and static RAM (`.data` + `.bss`). Check: both recorded here with the commit [L1]
  At `ad665f1c`: 1,378,288 B, static RAM 162,776 B (12,760 + 150,016).
- [x] 1.2 Add `release_max_level_info` to `log` in `firmware/esp32/Cargo.toml`, with a comment giving the reason (design D1). Check: `release esp32` builds about 31,600 B smaller than in 1.1, and its size is recorded here [L1]
  1,346,640 B (-31,648 B), measured alone on `ad665f1c`.
- [x] 1.3 Add `-Zlocation-detail=none` to `RUSTFLAGS` in `firmware/esp32/build.sh` for `esp32` only, with a comment giving the reason (design D2). Check: `release esp32` builds, its size is recorded here, the total gain is about 38,000 B, and the static RAM is not above 1.1 [L1]
  1,340,032 B (-38,256 B in all, headroom 82,832 B), static RAM 162,064 B (12,048 + 150,016).
- [x] 1.4 Update "Console and panics" in `firmware/esp32/README.md` (both settings, how to get Debug records back) and name the flag in `spikes/TOOLCHAIN.md` for upgrades. Check: the text matches the two files as changed

## 2. Verification

- [x] 2.1 Count the strings that name a `.rs` file in the application images of `release esp32` and `test esp32s3`. Check: almost none left on `esp32`, still more than 200 on `esp32s3` [L1]
  `release esp32`: 1 string left (64 in an image of 2026-12-25). `test esp32s3`: 226, and 235 in an image of 2026-12-23, before the log filter.
- [x] 2.2 Run `tools/check.sh` on the final tree (firmware builds, guard, L2 smoke). Check: every job passes [L1, L2]
  At `f12757be`: soak guard, host, firmware (4 images, lint, guard) and L2 smoke all passed.
- [x] 2.3 One code review by an agent that did not write the change. Check: no open finding
  Design review: go with fixes, applied. Code review: three low findings, corrected.

## 3. Hardware (owner)

- 3.1 Not run. The owner decided on 2026-12-26 that this change needs no check on a board, so it is verified at L1 and L2 only. It was: install `release esp32` by OTA on a dev board, still on the new image after 10 min, Info lines in the debug console [L3].

## Workflow follow-up

- Archive with `README.md` updated in the same commit (roadmap line, image size if named).
- The next change (mDNS responder) takes the size recorded in 1.3 as its reference.
