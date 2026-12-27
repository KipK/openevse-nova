Base and reference: `main` after `shared-json-codec`. Starting point: branch `probe/http-json-size`, commits `dfc5e4d3`, `1daf3bd0`, `f12db366`.

## 0. Gate

- [x] 0.1 Design review by a fresh `architect`. Check: no open high or medium finding
      Done 2026-12-26: go with fixes, all applied to the design and the tasks.
- [x] 0.2 Safety review of the design, for the flash path and `with_auth`. Check: no open finding
      Done 2026-12-26: go with fixes, all applied to the design and the tasks. No path found to a higher current, a lost Off or limit, a weaker authorization or a deadlock.

## 1. Firmware

- [x] 1.1 `raw_lock.rs` and the import lines (D1, D3). Check: no other use of embassy's `CriticalSectionRawMutex` in the crate, `test` and `emu` images included [L1]
      Done 2026-12-26: `rg CriticalSectionRawMutex` finds only `raw_lock.rs` and its importers, `logger.rs` by full path; `flash.rs` changes its import line only (D4). Clippy on `release esp32` and `test esp32s3`; `unsafe_policy` 8 passed, no allowlist entry needed (the crate is outside the workspace lint).
- [x] 1.2 One lock function behind `with_config`, `read_config`, `with_auth` (D2). Check: clippy; host tests of `config` pass [L1]
      Done 2026-12-26: `change_config`, `visit_config` and `change_auth`; a shared borrow stays a shared borrow, so there are three. Clippy on both kinds; tests of `config` pass.
- [x] 1.3 The five functions out of line. Check: tests of `config` pass [L1]
      Done 2026-12-26: attributes only; tests of `config` pass.
- [x] 1.4 Image size and static RAM of `release esp32`; each of 1.1 to 1.3 kept only if it still gains on the new reference. Check: 9,000 B or more in total; otherwise stop and tell the owner [L1]
      Done 2026-12-26, reference `94dc59a4`, same command: total 13,456 B, every step gains, so all three are kept. Static RAM unchanged at each step (`.data` 11,928 B, `.data.wifi` 540 B, `.bss` 148,208 B, main stack 35,920 B).

      | Image | Size (B) | Step |
      |---|---|---|
      | reference | 1,256,192 | |
      | 1.1 | 1,252,576 | -3,616 |
      | 1.2 | 1,245,024 | -7,552 |
      | 1.3 | 1,242,736 | -2,288 |
- [x] 1.5 `main_used` and `control_used` of `/debug/stats` on the images before and after, each after: PIN claim, login, PIN change, PUT of system, MQTT, access-point password and limits, one upload, one factory reset. Also the `entry` frame sizes of `config_task`, `answer_untokened` and the callers of the three functions in the `release esp32` ELF. Check: at most 256 B more each, or explained with at least 8 KB of main stack left [L1, L2]
      Done 2026-12-26 [L2: esp-emu, relay and simulator, one run per image; L1: ELF]. One unclaimed unit, all requests in one boot. The upload is this image with its last byte flipped (422 after every sector is written and read back), so that the unit does not restart and the marks stay readable: the switch itself is not covered. `control_used` 2,784 B of 7,936 B throughout, before and after.

      | `main_used` (B), `test esp32s3` | Before | After |
      |---|---|---|
      | boot, PIN claim, login, PIN change | 17,580 | 18,076 (+496) |
      | PUT system | 19,884 | 18,076 |
      | PUT MQTT, access-point password | 20,548 | 18,076 |
      | PUT limits, upload, factory reset | 20,548 | 18,200 (-2,348) |

      Frames in `release esp32` (B), and the deepest static path from each task (direct calls, closures attached by name; panics left out). `answer_untokened` is inlined in `Api::answer`, before and after.

      | Function | Before | After |
      |---|---|---|
      | `config_task` | 6,848 | 2,912, then closure 608, `poll_write` 2,576, `next_op` 5,296 |
      | `Api::answer` | 6,128 | 3,008 |
      | PUT MQTT (`begin_mqtt_put`) | 4,528 | 1,520 + closure 3,056 |
      | PUT system (`with_config`) | 2,144 | 560 + closure 1,632 |
      | PUT access-point password (`with_config`) | 1,680 | 144 + closure 1,600 |
      | PUT limits | in `Api::answer` | in `Api::answer` |
      | deepest path, HTTP task | 22,144 | 19,040 |
      | deepest path, `config` task | 13,776 | 18,320 (+4,544) |
      | deepest path, `main` task at boot | 17,440 | 17,904 (+464) |

      Over 256 B, explained. The first `main_used` row (+496) is the boot path of the `main` task (`http::init`, then `refresh_system_digest`): the closure given to `with_config` has a frame of its own. `config` task: `poll_write` and `next_op` no longer share the frame of `config_task`, so a store goes 4.5 KB deeper, still below the deepest path, which is HTTP and loses 3.1 KB. About 16 KB of the 35,920 B main stack stay free on the classic chip by this estimate (interrupt frames not counted).
      ELF check asked by 2.1, made here for the reviewer: `hold_handler` calls nothing; no `spiflash_*` function, and none of `FlashStorage::read_nor`, `write_nor`, `erase`, reaches `raw_lock::enter` or `exit`, directly or through another function.

## 2. Reviews and checks

- [x] 2.1 One code review by a read-only `senior-dev` (concurrency): D3 checked function by function, and in the `release esp32` ELF `hold_handler` and the `spiflash_*` functions call neither `enter` nor `exit`. Check: no open finding
      Done 2026-12-26: go, no high or medium finding; D3 holds in the source and in the ELF. The two findings on this file are applied. Kept as is: `enter` and `exit` as safe functions (private, one caller). Without `#[inline(never)]` on `next_op` or `poll_write` the image grows by 460 or 696 B and the deepest path does not move: all five kept.
- [x] 2.4 Safety review of the diff. Check: no open finding
      Done 2026-12-26: go with fixes, no defect in the code. The fixes are the wording of 2.3 and 3.1.
- [x] 2.2 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]
      Done 2026-12-26: every job passes (images 281 s, host 246 s, L2 smoke 262 s). The first run failed on `mqtt_never_acts`: the lock type was not in the list of what `mqtt.rs` may name; added there, no firmware change. `release esp32` 1,242,736 B.
- [x] 2.3 The whole L2 suite on the final tree, before the merge (`nightly.yml` on the branch): the change touches every exchange between the two cores. Check: all pass, single-core cases included; the skips are listed here, and only the manual soak and wear tests may skip [L2]
      Done 2026-12-26 [L2]: GitHub run 51992618042, firmware sources of the final tree. `test esp32s3`: 451 passed, 18 skipped, 1 failed; `emu esp32`: 13 passed (the rest needs the radio). The failure, `test_scenario_hostname_sent_in_the_lease_request`, was in the test: a trace of esp-emu cut the line it looks for, and the unit's log is right. Corrected, passes on the log of the failure and 3 of 3 on the image. Skips, all on tests run by hand: soak (9) and wear (1), the comparison with an older `main` (5), the 8 min SNTP schedule, an image with the real SNTP port, a chain without `$` (1 each).

## 3. Hardware (owner)

- [x] 3.1 On the test charger: 20 settings saved in a row while the page and MQTT are connected, then one firmware update. Check: the uptime shows no restart other than the update's; after it, every setting read again has the value saved [L3]
      Result (2026-12-27, build `43fc58c`, updated to `bfd5036`): 20 saves (load shedding and solar settings) of 70 to 80 ms each, all read back; no restart; every setting the same after the update
- [x] 3.2 On the classic dev board, `test esp32` images before and after, with a controller or the simulator on the link, MQTT and the page connected. At least 3 runs of 10 min per image, `POST /debug/stats-reset` before each, the same script for all: limits PUTs (`applier_run_worst_us` moves on nothing else), other settings, commands, Off included. Check, on `/debug/stats` at the end of each run [L3]:
      - every run: `stuck_turns` and `hold_timeouts` 0, `gap_worst_ms` below 2,000, at least 8 KB of the main stack free (`main_total` - `main_used`), `control_used` noted;
      - worst of the runs after, against the worst before: `applier_run_worst_us` and `slots_run_worst_us` at most 10 µs more than the highest run before; `core0_lag_worst_us`, `snapshot_age_worst_ms`, `hold_answer_worst_us` and `holds_retried` within the spread of the runs before, or explained.
      Waived by the owner (2026-12-27): not run. The 20 saves of 3.1 took 70 to 80 ms each on the test charger, with no error and no restart; a slowdown too small to notice in use is not excluded
