Base and reference: `main` after `shared-json-codec`. Starting point: branch `probe/http-json-size`, commits `dfc5e4d3`, `1daf3bd0`, `f12db366`.

## 0. Gate

- [x] 0.1 Design review by a fresh `architect`. Check: no open high or medium finding
      Done 2026-12-26: go with fixes, all applied to the design and the tasks.
- [x] 0.2 Safety review of the design, for the flash path and `with_auth`. Check: no open finding
      Done 2026-12-26: go with fixes, all applied to the design and the tasks. No path found to a higher current, a lost Off or limit, a weaker authorization or a deadlock.

## 1. Firmware

- [ ] 1.1 `raw_lock.rs` and the import lines (D1, D3). Check: no other use of embassy's `CriticalSectionRawMutex` in the crate, `test` and `emu` images included [L1]
- [ ] 1.2 One lock function behind `with_config`, `read_config`, `with_auth` (D2). Check: clippy; host tests of `config` pass [L1]
- [ ] 1.3 The five functions out of line. Check: tests of `config` pass [L1]
- [ ] 1.4 Image size and static RAM of `release esp32`; each of 1.1 to 1.3 kept only if it still gains on the new reference. Check: 9,000 B or more in total; otherwise stop and tell the owner [L1]
- [ ] 1.5 `main_used` and `control_used` of `/debug/stats` on the images before and after, each after: PIN claim, login, PIN change, PUT of system, MQTT, access-point password and limits, one upload, one factory reset. Also the `entry` frame sizes of `config_task`, `answer_untokened` and the callers of the three functions in the `release esp32` ELF. Check: at most 256 B more each, or explained with at least 8 KB of main stack left [L1, L2]

## 2. Reviews and checks

- [ ] 2.1 One code review by a read-only `senior-dev` (concurrency): D3 checked function by function, and in the `release esp32` ELF `hold_handler` and the `spiflash_*` functions call neither `enter` nor `exit`. Check: no open finding
- [ ] 2.2 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]
- [ ] 2.3 On the final `test esp32s3` image, before the merge: `test_auth`, `test_installer`, `test_reset`, `test_config_storage`, `test_flash_churn` (without soak), `test_mqtt_off_store`, `test_ota`, `test_ota_hold`, `test_ota_refusals` (images of `ci-run.sh nova build`; the smoke of 2.2 has none of them). Check: all pass, single-core cases included [L2]

## 3. Hardware (owner)

- [ ] 3.1 On the test charger: 20 settings saved in a row while the page and MQTT are connected, then one firmware update. Check: no restart other than the update's, every setting stored; on a dev board with the `test` images before and after, 10 min of the same load with settings saved: `stuck_turns` and `hold_timeouts` 0, `applier_run_worst_us` at most 10 µs more, `gap_worst_ms`, `snapshot_age_worst_ms`, `hold_answer_worst_us` and `holds_retried` not clearly worse [L3]
