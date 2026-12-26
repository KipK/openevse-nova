Base and reference: `main` after `shared-json-codec`. Starting point: branch `probe/http-json-size`, commits `dfc5e4d3`, `1daf3bd0`, `f12db366`.

## 0. Gate

- [x] 0.1 Design review by a fresh `architect`. Check: no open high or medium finding
      Done 2026-12-26: go with fixes, all applied to the design and the tasks.
- [ ] 0.2 Safety review of the design, for the flash path and `with_auth`. Check: no open finding

## 1. Firmware

- [ ] 1.1 `raw_lock.rs` and the import lines (D1, D3). Check: no other use of embassy's `CriticalSectionRawMutex` in the crate, `test` and `emu` images included [L1]
- [ ] 1.2 One lock function behind `with_config`, `read_config`, `with_auth` (D2). Check: clippy; host tests of `config` pass [L1]
- [ ] 1.3 The five functions out of line. Check: tests of `config` pass [L1]
- [ ] 1.4 Image size and static RAM of `release esp32`; each of 1.1 to 1.3 kept only if it still gains on the new reference. Check: 9,000 B or more in total; otherwise stop and tell the owner [L1]
- [ ] 1.5 `main_used` and `control_used` of `/debug/stats` after the same L2 scenario on the images before and after. Check: at most 256 B more each, stack reserves kept [L2]

## 2. Reviews and checks

- [ ] 2.1 One code review by a read-only `senior-dev` (concurrency): D3 checked function by function. Check: no open finding
- [ ] 2.2 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]

## 3. Hardware (owner)

- [ ] 3.1 On the test charger: 20 settings saved in a row while the page and MQTT are connected, then one firmware update. Check: no restart other than the update's, every setting stored; on a dev board with the `test` images before and after, the worst control turn of `/debug/stats` grows by 5 % at most [L3]
