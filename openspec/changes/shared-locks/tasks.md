Base and reference: `main` after `shared-json-codec`. Starting point: branch `probe/http-json-size`, commits `dfc5e4d3`, `1daf3bd0`, `f12db366`.

## 0. Gate

- [ ] 0.1 Design review by a fresh `architect`. Check: no open high or medium finding

## 1. Firmware

- [ ] 1.1 `raw_lock.rs` and the import lines (D1, D3). Check: no other use of embassy's `CriticalSectionRawMutex` in the crate, `test` and `emu` images included [L1]
- [ ] 1.2 One lock function behind `with_config`, `read_config`, `with_auth` (D2). Check: clippy; host tests of `config` pass [L1]
- [ ] 1.3 The five functions out of line. Check: tests of `config` pass [L1]
- [ ] 1.4 Image size and static RAM of `release esp32`; each of 1.1 to 1.3 kept only if it still gains on the new reference. Check: 9,000 B or more in total; otherwise stop and tell the owner [L1]

## 2. Reviews and checks

- [ ] 2.1 One code review by a read-only `senior-dev` (concurrency): D3 checked function by function. Check: no open finding
- [ ] 2.2 `tools/check.sh` on the final tree. Check: every job passes; worst control turn of `/debug/stats` compared with the reference image [L1, L2]

## 3. Hardware (owner)

- [ ] 3.1 On the test charger: 20 settings saved in a row while the page and MQTT are connected, then one firmware update. Check: no restart other than the update's, every setting stored [L3]
