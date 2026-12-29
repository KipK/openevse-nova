# Tasks

## 1. Code

- [x] 1.1 `reader_bus.rs`, the wrapped I2C, the restart, the flash calls and the PIN hashing: D1 to D5. Line levels: D6. Check: clippy of the firmware, `build.sh release esp32` passes its gate, size noted here. Done 2026-12-30: 1,366,784 B (+2,160 B, headroom 56,080 B)
- [x] 1.2 One code review of the restart and flash paths. Check: no high finding left. Done 2026-12-29: no high finding; the PIN hashing also cut transfers, the restart kept the bus during its log flush, the bound had no margin: corrected

- [x] 1.3 End of a cut transfer at start: D7. Check: a reader modelled bit by bit, cut at every bit of every byte, acknowledges the next transfer [L1]. Done 2026-12-30

## 2. Emulator

- [x] 2.1 Restart, login and stored Off with a reader stuck in a transfer. Check: `test_rfid_faults.py` and `test_reset.py` pass [L2]. Done 2026-12-30: 18 passed; also three login tests of `test_auth.py` and two of `test_ota.py`

## 3. Hardware

- [ ] 3.1 Test charger: this version installed by an update, 5 restarts of Nova, 10 logins; the reader answers after each one [L3]. The fault is rare, so this shows that nothing broke, not that the cause is found (owner, 2026-12-29: no long series on real hardware)
