# Tasks

## 1. Code

- [x] 1.1 `reader_bus.rs`, the wrapped I2C, the restart, the flash calls and the PIN hashing: D1 to D5. Line levels: D6. Check: clippy of the firmware, `build.sh release esp32` passes its gate, size noted here. Done 2026-12-30: 1,366,784 B (+2,160 B, headroom 56,080 B)
- [x] 1.2 One code review of the restart and flash paths. Check: no high finding left. Done 2026-12-29: no high finding; the PIN hashing also cut transfers, the restart kept the bus during its log flush, the bound had no margin: corrected

- [x] 1.3 End of a cut transfer at start: D7. Check: a reader modelled bit by bit, cut at every bit of every byte, acknowledges the next transfer [L1]. Done 2026-12-30
- [x] 1.4 Fewer transfers and the new removal time: D8, D9, both guides. Check: a poll takes 6 transfers, the filter's tests with the new times [L1]. Done 2026-12-30

## 2. Emulator

- [x] 2.1 Restart, login and stored Off with a reader stuck in a transfer. Check: `test_rfid_faults.py` and `test_reset.py` pass [L2]. Done 2026-12-30: 18 passed; also three login tests of `test_auth.py` and two of `test_ota.py`
- [x] 2.2 The new pace. Check: `test_rfid.py`, `test_rfid_admin.py`, `test_rfid_remote.py` and `test_rfid_faults.py` pass [L2]. Done 2026-12-30: 16 of 17 passed; `an_unknown_badge_shows_and_wakes` tapped too fast for the new pace, passed once adapted. The bounds of D2 and D10 were raised after that run: three tests run again, passed

## 3. Hardware

- [x] 3.1 Test charger: this version installed by an update, 5 restarts of Nova, 10 logins; the reader answers after each one [L3]. The fault is rare, so this shows that nothing broke, not that the cause is found (owner, 2026-12-29: no long series on real hardware). Done 2026-12-30 with `c26d611` (1,367,552 B, headroom 55,312 B): two updates, both made by a corrected image, 5 restarts and 10 logins; the reader answers after each one
- [x] 3.2 The owner's badge at the new pace on the test charger: held about one second it starts, away three seconds and back it stops, left on the reader it counts once [L3]. Done 2026-12-30 by the owner: all three
