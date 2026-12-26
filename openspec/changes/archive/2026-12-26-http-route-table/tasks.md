Base: `main` after `shared-json-codec`. The firmware half was tried on `probe/http-json-size`, commit `3ab98dba`.

## 0. Gate

- [x] 0.1 Design review by a fresh `architect`. Check: no open high or medium finding
      Done 2026-12-26: go with fixes, all applied; the table and the grouped calls are the reviewer's shape.

## 1. Tests first

- [x] 1.1 On the present code: the host test and the emulator test of D5 (`tests/l2/test_api_routes.py`). Check: both pass before any other change; every row of `ROUTES` is in the host test [L1, L2]
      Done 2026-12-26 on the present code. `crates/api/tests/http_routes.rs`: 43 routes with every combination of nine faults,
      10 methods, queries, bounds; a call is named by its `Debug`, without the group around it and the word `Installer`, so the
      grouped calls of D3 keep their names less `Installer` (`PutInstallerLimits` becomes `PutLimits`). The coverage of `ROUTES`
      is a test in `route/tests.rs`. `tests/l2/test_api_routes.py`: 8 tests, 12 s, every route with a session and every
      installer route without one. Mutations of the present code, all seen: ten in `route.rs`, six in the firmware.

## 2. Code

- [x] 2.1 The endpoint table (D1, D2). Check: the host test of 1.1 passes unchanged; one installer row built without its constructor does not compile or fails it; a duplicate row fails a test [L1]
      Done 2026-12-26: the test of 1.1 is unchanged. Planted and seen: a restart row without a constructor, or with `open`, does
      not compile, nor does a login or PIN row with `installer`; a gate built by hand in a row, a duplicate row and a row missing from the
      host test each fail a test.
- [x] 2.2 The grouped calls and one match in the firmware, the call routed once (D3, D4); the steps of `call_path_router_service` in the module doc. Check: no `_` arm on `Call`, `Command` or `InstallerCall`; clippy; static RAM and HTTP task size do not grow on `release esp32` and `test esp32s3`, image size recorded; the emulator test of 1.1 passes unchanged [L1, L2]
      Done 2026-12-26: a call without its arm does not compile, tried in `http.rs` and in `installer_path.rs`. `release esp32`
      1,256,480 to 1,256,176 B, `test esp32s3` 1,320,416 to 1,321,312 B; `.bss` unchanged, `.data` 32 B less; HTTP tasks unchanged
      (27,328 B on the station, 11,712 B on the access point).

## 3. Reviews and checks

- [x] 3.1 One code review, readability included, and the `safety-reviewer`. Check: no open finding
      Done 2026-12-26: both reviews find the behaviour unchanged (400,000 random requests, old router against new); their findings
      on names, docs and tests are closed. Every gated row, GETs included, is now asked for its 401 and its closed body.
      Safety self-check: 1 OK, 2 OK (no new await), 3 OK (held token unchanged), 4 N/A (no write), 5 OK (order pinned), 6 OK (tested).
- [x] 3.2 `tools/check.sh` on the final tree. Then the full L2 smoke once, which `tools/check.sh` does not run (A6). Check: every job passes [L1, L2]
      Done 2026-12-26 on `94dc59a4`: every job of `tools/check.sh` passes (924 s) [L1, L2]. Whole L2 suite, GitHub run 51988457106: `test esp32s3` 452 passed, 18 skipped (soak, wear and other tests run by hand), `emu esp32` 13 passed; one shard run again, as the download of esp-emu had failed before any test [L2].
