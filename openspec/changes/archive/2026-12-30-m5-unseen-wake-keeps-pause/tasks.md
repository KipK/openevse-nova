## 1. Charger (`crates/evse-core`)

- [x] 1.1 Reproduce both defects. Check: the three new tests fail on `main` in each of their cases [L1]. Done 2026-12-30; the first defect also exists after a handled reboot without any cut
- [x] 1.2 D1 and D2, and the oracle of the random tests: a wake by the controller itself is a press only with a kept button. Check: fmt, clippy, `cargo test -p evse-core`, `charger_invariants` at its default size [L1]. Done 2026-12-30: 3,391 tests of `evse-core`, `config` and `api` pass, `charger_invariants` included; each line that clears `link_up`, and the test of an owned button, fails a test when removed
- [x] 1.3 `safety-reviewer` on the design and the code. Check: no high finding left. Done 2026-12-30: no high finding. Fixed: a button found disabled after it was once kept (a wake ended the pause, which `main` did not do), two flags not covered by a test, facts A3 and A4, two failure modes, scenarios that said "not owned" for "kept"

## 2. End

- [x] 2.1 L2 smoke, `build.sh release esp32` within its gate. Done 2026-12-30: 7 tests on `test esp32s3`, 13 on `emu esp32`; `release esp32` 1,397,104 B (headroom 25,760 B). None of them plays the two cases, which are L1 only. CI runs after the push
- [x] 2.2 Archive with `README.md`

No hardware check: the cases need lost bytes at a chosen moment, which a charger cannot be made to produce.

## Safety self-check (1.2)

1. Check then use: the link events, the flags and the reading are judged in one synchronous `observe` call, line by line.
2. Await points: none in this path.
3. Cancellation and drop: plain state of `Charger`; `after_cut` ends only with a reading on a synced link, so a resync that fails keeps it.
4. Partial failure: nothing is written; a `$FF B 0` without an answer leaves the button "not known", the safe side.
5. Time and ordering: no clock is compared. A cut, a reboot or an installer resync clears `link_up` before `link_synced` is judged, and both before the reading.
6. Invariants: the two flags feed only the end of a user pause by a wake; commands, badge, Boost, dwell, off time and currents are untouched. The random tests judge every wake by the controller itself as no press, but with a kept button. No test of `evse-core` can submit an installer command (`InstallerGrant`, policy of `rapi`): that resync is tested on the latches.
